//! Raquete em 3D a partir da mancha de cor.
//!
//! - Inclinação: a face redonda inclinada vira elipse; menor/maior = cos(ângulo).
//! - Avanço: a raquete cresce na imagem quando se aproxima da câmera.
//!
//! Limite de uma câmera só: face "aberta 20°" e "fechada 20°" dão a mesma elipse.
//! O sentido vem do movimento: golpe para baixo fecha a face; nos outros casos ela
//! abre, ou vira para o lado do golpe.

use super::{Body, RacketObs, L_ELBOW, L_SHOULDER, L_WRIST, R_ELBOW, R_SHOULDER, R_WRIST};
use macroquad::math::{vec2, vec3, Vec2, Vec3};

/// Diâmetro típico da borracha, em metros.
const FACE: f32 = 0.15;
/// tan(metade do campo de visão vertical) de uma webcam comum (~45°).
const TAN_HALF: f32 = 0.42;
/// Abaixo disto a elipse é ruído do sensor, não inclinação.
const MIN_TILT: f32 = 0.26;

#[derive(Clone, Copy, Debug)]
pub struct Paddle3 {
    #[allow(dead_code)]
    pub t: f64,
    /// Normal da face: x direita, y cima, z em direção à câmera (à mesa, no jogo).
    pub normal: Vec3,
    /// Inclinação, em radianos.
    pub tilt: f32,
    /// Velocidade de avanço em direção à câmera, m/s.
    pub forward: f32,
    /// Eixo da inclinação, y para cima, sem sentido definido.
    pub axis: Vec2,
}

impl Default for Paddle3 {
    fn default() -> Self {
        Paddle3 { t: 0.0, normal: Vec3::Z, tilt: 0.0, forward: 0.0, axis: Vec2::Y }
    }
}

/// Velocidade de avanço a partir de distâncias medidas (filtro alfa-beta, com limite
/// físico de ~10 m/s para descartar saltos de medida).
#[derive(Default)]
#[allow(dead_code)]
pub struct DepthFilter {
    last: Option<(f64, f32)>,
    pub forward: f32,
}

#[allow(dead_code)]
impl DepthFilter {
    pub fn update(&mut self, t: f64, dist: f32) -> f32 {
        match self.last.filter(|l| t > l.0 && t - l.0 < 0.25) {
            Some((t0, d0)) => {
                let dt = (t - t0) as f32;
                let pred = d0 - self.forward * dt;
                let r = (dist - pred).clamp(-10.0 * dt, 10.0 * dt);
                self.last = Some((t, pred + 0.9 * r));
                self.forward = (self.forward - 0.8 * r / dt).clamp(-12.0, 12.0);
            }
            None => {
                self.last = Some((t, dist));
                self.forward = 0.0;
            }
        }
        self.forward
    }
}

/// Distância à câmera de algo com `real` metros que aparece com `size` alturas de imagem.
pub fn distance(real: f32, size: f32) -> f32 {
    real / (size.max(1e-4) * 2.0 * TAN_HALF)
}

#[derive(Default)]
pub struct PaddleEstimator {
    /// Jogando com a mão: não há face redonda para medir o ângulo.
    pub hand: bool,
    have: bool,
    ratio: f32,
    /// Direção do achatamento na imagem (y para baixo).
    squash: Vec2,
    diam: f32,
    last: Option<(f64, f32)>,
    forward: f32,
    /// Comprimento do braço e do antebraço, em troncos, aprendidos pelo maior
    /// tamanho visto: braço apontando para a câmera aparece mais curto.
    arm_len: Option<(f32, f32)>,
    arm_last: Option<(f64, f32)>,
    arm_v: f32,
    arm_seen: f64,
    arm_trust: f32,
}

impl PaddleEstimator {
    /// Mão: face virtual levemente aberta; o movimento decide o resto.
    const HAND_TILT: f32 = 0.30;

    /// Velocidade de avanço atual, m/s.
    #[allow(dead_code)]
    pub fn forward(&self) -> f32 {
        if self.have { self.fused(0.0) } else { self.arm_v }
    }

    pub fn tilt(&self) -> f32 {
        if self.hand {
            return Self::HAND_TILT;
        }
        let t = if self.have { self.ratio.clamp(-1.0, 1.0).acos() } else { 0.0 };
        if t < MIN_TILT { 0.0 } else { t }
    }
    pub fn axis(&self) -> Vec2 {
        if self.hand {
            return Vec2::Y;
        }
        vec2(self.squash.x, -self.squash.y).normalize_or(Vec2::Y)
    }

    /// Profundidade pelo braço: quanto o braço e o antebraço aparecem encurtados.
    /// Chamar com a pose mais recente (repetir a mesma não faz nada).
    pub fn arm(&mut self, b: &Body, right: bool) {
        if b.t <= self.arm_seen {
            return;
        }
        self.arm_seen = b.t;
        let (s, e, w) = if right { (R_SHOULDER, R_ELBOW, R_WRIST) } else { (L_SHOULDER, L_ELBOW, L_WRIST) };
        if !(b.ok(s) && b.ok(e) && b.ok(w)) {
            return;
        }
        let k = b.scale().max(0.03);
        let du = b.j[s].p.distance(b.j[e].p) / k;
        let df = b.j[e].p.distance(b.j[w].p) / k;
        let (mut lu, mut lf) = self.arm_len.unwrap_or((0.62, 0.55));
        // Sobe rápido quando vê o braço mais comprido; desce devagar (erro da pose).
        for (l, d) in [(&mut lu, du), (&mut lf, df)] {
            *l = if d > *l { *l + (d.min(1.0) - *l) * 0.3 } else { *l - 0.0006 };
            *l = l.clamp(0.4, 0.95);
        }
        self.arm_len = Some((lu, lf));
        let z = ((lu * lu - du * du).max(0.0).sqrt() + (lf * lf - df * df).max(0.0).sqrt()) * 0.5;
        // Com o braço quase todo de lado, um erro pequeno na imagem vira um erro enorme
        // na profundidade (raiz perto de zero): aí o braço vale pouco.
        let worst = (du / lu).max(df / lf);
        self.arm_trust = (1.0 - (worst - 0.55) / 0.4).clamp(0.0, 1.0);
        if let Some((t0, z0)) = self.arm_last.filter(|l| b.t - l.0 < 0.25) {
            let v = ((z - z0) / (b.t - t0) as f32).clamp(-10.0, 10.0);
            self.arm_v += (v - self.arm_v) * 0.6;
        } else {
            self.arm_v = 0.0;
        }
        self.arm_last = Some((b.t, z));
    }

    /// Avanço medido pelas duas pistas, para quem quiser comparar.
    #[cfg(test)]
    pub fn parts(&self) -> (f32, f32) {
        (self.forward, self.arm_v)
    }

    /// `scale`: tronco em alturas de imagem (~0,5 m).
    pub fn update(&mut self, o: &RacketObs, scale: f32) -> Paddle3 {
        let speed = o.v.length() / scale.max(0.03);
        // Mancha muito esticada = borrão forte (pouca luz): o tamanho deste quadro não
        // vale, e o filtro segue pela última velocidade.
        let mut measured = o.shape.is_some();
        if let Some(s) = o.shape {
            let (mut major, mut minor, axis) = s.axes();
            let stretched = !self.hand && major > minor * 1.45 && speed > 2.5;
            // Rápido de lado (> ~2,5 m/s na imagem), o borrão estica ou dilui a mancha.
            // Golpe para a frente quase não anda na imagem, só cresce: continua medido.
            // O pior caso de exposição é o intervalo entre quadros: o borrão esperado
            // tem de ser pequeno perto do tamanho da raquete.
            let frame = self.last.map_or(1.0 / 30.0, |l| (o.t - l.0).clamp(1.0 / 60.0, 1.0 / 15.0)) as f32;
            let blur = o.v.length() * frame;
            measured &= !stretched && speed < 5.0 && (self.diam <= 0.0 || blur < self.diam * 0.3);
            if self.hand {
                // Mão não é redonda: o tamanho é a média geométrica dos eixos.
                let g = (major * minor).sqrt();
                (major, minor) = (g, g);
            }
            if speed < 2.5 && major > 0.0 {
                // Parada ou devagar: a forma é confiável.
                let ratio = (minor / major).clamp(0.15, 1.0);
                let mut sq = vec2(-axis.y, axis.x);
                if self.have && sq.dot(self.squash) < 0.0 {
                    sq = -sq;
                }
                if !self.have {
                    (self.ratio, self.squash, self.diam, self.have) = (ratio, sq, major, true);
                }
                self.ratio += (ratio - self.ratio) * 0.5;
                self.squash = self.squash.lerp(sq, 0.5).normalize_or(sq);
                self.diam += (major - self.diam) * 0.5;
            } else if self.have && measured {
                // Rápida: o borrão estica a mancha na direção do movimento; a largura no
                // eixo menor da própria mancha continua valendo. (A velocidade medida
                // chega atrasada e torta; o eixo da mancha é deste quadro.)
                let u = vec2(-axis.y, axis.x);
                let e1 = vec2(-self.squash.y, self.squash.x);
                let f = (u.dot(e1).powi(2) + (self.ratio * u.dot(self.squash)).powi(2)).sqrt().max(0.3);
                self.diam += (minor.min(s.width(u)) / f - self.diam) * 0.6;
            }
        }
        // Distância à câmera pelo tamanho aparente; o que importa é a variação.
        let mut out = Paddle3 { t: o.t, ..Default::default() };
        if self.have && self.diam > 0.005 {
            let real = if self.hand { 0.09 } else { FACE };
            let dist = real / (self.diam * 2.0 * TAN_HALF);
            // Filtro alfa-beta: prevê a distância pela velocidade e corrige pelo erro.
            // Dá velocidade com menos ruído e menos atraso que diferença + média.
            match self.last.filter(|l| o.t > l.0 && o.t - l.0 < 0.25) {
                // Sem medida: não mexe na distância. Na próxima medida, a velocidade sai
                // da diferença ao longo de todo o intervalo.
                Some(_) if !measured => self.forward *= 0.8,
                Some((t0, d0)) => {
                    let dt = (o.t - t0) as f32;
                    let pred = d0 - self.forward * dt;
                    // Nenhuma mão muda de distância mais rápido que ~10 m/s: o excesso é
                    // erro de medida e não entra.
                    let r = (dist - pred).clamp(-10.0 * dt, 10.0 * dt);
                    // Ganhos altos: com a borda suave o ruído é baixo, e suavizar só atrasaria.
                    let (a, b) = (0.9, 0.8);
                    self.last = Some((o.t, pred + a * r));
                    self.forward = (self.forward - b * r / dt).clamp(-12.0, 12.0);
                }
                None => {
                    self.last = Some((o.t, dist));
                    self.forward = 0.0;
                }
            }
            let tilt = self.tilt();
            // Achatamento na imagem → eixo no espaço com y para cima.
            let a = self.axis();
            let up_v = vec2(o.v.x, -o.v.y) / scale.max(0.03) * 0.5; // m/s
            let along = up_v.dot(a);
            let sign = if up_v.y < -1.2 && a.y.abs() > 0.5 {
                -a.y.signum() // golpe para baixo: face fechada
            } else if along.abs() > 0.6 && a.x.abs() > 0.7 {
                along.signum() // virada para o lado do golpe
            } else if a.y.abs() > 0.3 {
                a.y.signum() // aberta
            } else {
                1.0
            };
            let (s, c) = tilt.sin_cos();
            out.normal = vec3(a.x * sign * s, a.y * sign * s, c).normalize_or(Vec3::Z);
            out.tilt = tilt;
            out.forward = self.fused(speed);
            out.axis = a;
        }
        if !self.have {
            out.forward = self.arm_v;
        }
        out
    }

    /// Junta as duas pistas. O tamanho é rápido mas ruidoso (pior com borrão e com a
    /// mão, que não é redonda); o braço é mais estável, mas vem da pose, mais lenta.
    fn fused(&self, speed: f32) -> f32 {
        if self.arm_last.is_none() {
            return self.forward;
        }
        // Nos testes o braço só ajuda quando o tamanho é pouco confiável: com a mão.
        let _ = speed;
        let (ws, wa) = if self.hand { (0.6, 0.35 * self.arm_trust) } else { (1.0, 0.0) };
        (self.forward * ws + self.arm_v * wa) / (ws + wa)
    }
}

#[cfg(test)]
mod tests {
    use super::super::racket::Shape;
    use super::*;

    /// Covariância de uma elipse cheia com eixos `a`,`b` (diâmetros) e ângulo `th`.
    fn ellipse(a: f32, b: f32, th: f32) -> Shape {
        let (l1, l2) = ((a / 4.0).powi(2), (b / 4.0).powi(2));
        let (s, c) = th.sin_cos();
        Shape { cov: [l1 * c * c + l2 * s * s, l1 * s * s + l2 * c * c, (l1 - l2) * s * c] }
    }

    fn obs(t: f64, shape: Shape, v: Vec2) -> RacketObs {
        RacketObs { p: vec2(0.6, 0.5), v, t, by_color: true, shape: Some(shape) }
    }

    /// Golpe para a frente simulado com ruído realista: compara o erro da velocidade de
    /// avanço medida só pelo tamanho, só pelo braço e pelas duas juntas.
    #[test]
    fn profundidade_com_duas_pistas() {
        use super::super::{Joint, Body};
        let mut seed = 17u32;
        let mut noise = move |a: f32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * a
        };
        let (scale, d_body) = (0.25f32, FACE / 0.075 / (2.0 * TAN_HALF) * 0.6);
        let (lu, lf) = (0.62f32, 0.55f32); // troncos
        // Ângulo do braço: 0 = para o lado, 1 = apontando para a câmera.
        let swing = |t: f32| {
            let ph = t % 1.2;
            let e = |k: f32| {
                let k = k.clamp(0.0, 1.0);
                k * k * (3.0 - 2.0 * k)
            };
            // Avança em 0,25 s, segura, e volta devagar.
            (0.15 + 0.8 * (e((ph - 0.5) / 0.25) - e((ph - 0.85) / 0.3)), 0.0)
        };
        let mut est = [PaddleEstimator::default(), PaddleEstimator::default(), PaddleEstimator::default()];
        let mut err = [0.0f32; 3];
        let mut n = 0;
        for i in 0..(60.0 * 6.0) as usize {
            let t = i as f32 / 60.0;
            let (a, _) = swing(t);
            let ang = a * std::f32::consts::FRAC_PI_2 * 0.9;
            // Profundidade real da mão (m) e sua derivada numérica.
            let depth = |a: f32| (lu + lf) * (a * std::f32::consts::FRAC_PI_2 * 0.9).sin() * 0.5;
            let true_v = (depth(swing(t + 0.005).0) - depth(swing(t - 0.005).0)) / 0.01;
            let (du, df) = (lu * ang.cos(), lf * ang.cos());
            if i % 2 == 0 {
                // Pose a 30 Hz, chega 45 ms atrasada, com 2 cm de ruído por junta.
                let tp = t - 0.045;
                let (ap, _) = swing(tp.max(0.0));
                let angp = ap * std::f32::consts::FRAC_PI_2 * 0.9;
                let sh = vec2(0.70, 0.40);
                let el = sh + vec2(lu * angp.cos(), 0.0) * scale;
                let wr = el + vec2(lf * angp.cos(), 0.0) * scale;
                let mut j = [Joint::default(); 17];
                let mut set = |k: usize, p: Vec2| j[k] = Joint { p: p + vec2(noise(0.01), noise(0.01)), conf: 0.9, ..Default::default() };
                set(L_SHOULDER, vec2(0.52, 0.40));
                set(R_SHOULDER, sh);
                set(R_ELBOW, el);
                set(R_WRIST, wr);
                set(super::super::L_HIP, vec2(0.56, 0.65));
                set(super::super::R_HIP, vec2(0.66, 0.65));
                let b = Body { j, t: tp as f64 };
                est[1].arm(&b, true);
                est[2].arm(&b, true);
            }
            // Raquete: tamanho pela distância, 2% de ruído (borda suave, ver racket.rs).
            let dist = d_body - depth(a);
            let diam = FACE / (dist * 2.0 * TAN_HALF) * (1.0 + noise(0.02));
            let o = RacketObs {
                p: vec2(0.70 + (du + df) * scale, 0.4),
                v: vec2(true_v * 0.3, 0.0),
                t: t as f64,
                by_color: true,
                shape: Some(ellipse(diam, diam, 0.0)),
            };
            if i % 2 == 0 {
                let out = [est[0].update(&o, scale), est[1].update(&o, scale), est[2].update(&o, scale)];
                if t > 1.0 {
                    let (sz, arm) = est[2].parts();
                    let got = [out[0].forward, arm, out[2].forward];
                    let _ = sz;
                    for k in 0..3 {
                        err[k] += (got[k] - true_v).powi(2);
                    }

                    n += 1;
                }
            }
        }
        let rms = err.map(|e| (e / n as f32).sqrt());
        println!("erro da velocidade de avanço (m/s): só tamanho {:.2}, só braço {:.2}, juntos {:.2}", rms[0], rms[1], rms[2]);
        assert!(rms[0] < 0.7 && rms[2] < 0.7, "{rms:?}");
    }

    #[test]
    fn eixos_da_elipse() {
        let (a, b, ax) = ellipse(0.08, 0.04, 0.5).axes();
        assert!((a - 0.08).abs() < 1e-4 && (b - 0.04).abs() < 1e-4);
        assert!((ax.y / ax.x - 0.5f32.tan()).abs() < 1e-3);
    }

    #[test]
    fn inclinacao_e_avanco() {
        let mut e = PaddleEstimator::default();
        // Face aberta 40°: achatada na vertical, 0,766 da largura.
        let mut p = Paddle3::default();
        for i in 0..10 {
            p = e.update(&obs(i as f64 / 30.0, ellipse(0.08, 0.08 * 40f32.to_radians().cos(), 0.0), Vec2::ZERO), 0.25);
        }
        assert!((p.tilt.to_degrees() - 40.0).abs() < 2.0, "{}", p.tilt.to_degrees());
        assert!(p.normal.y > 0.6 && p.normal.z > 0.7, "aberta: {:?}", p.normal);
        // Avança 2 m/s em direção à câmera: cresce na imagem.
        let d0 = FACE / (0.08 * 2.0 * TAN_HALF);
        for i in 0..10 {
            let t = 1.0 + i as f64 / 30.0;
            let d = d0 - 2.0 * (i as f32 / 30.0);
            let diam = FACE / (d * 2.0 * TAN_HALF);
            p = e.update(&obs(t, ellipse(diam, diam * 0.766, 0.0), Vec2::ZERO), 0.25);
        }
        assert!((p.forward - 2.0).abs() < 0.3, "{}", p.forward);
        // Golpe rápido para baixo: face fechada.
        p = e.update(&obs(2.0, ellipse(0.08, 0.06, 0.0), vec2(0.0, 1.5)), 0.25);
        assert!(p.normal.y < -0.3, "fechada: {:?}", p.normal);
    }
}
