//! Quanto a raquete (ou a mão) está à frente do corpo, medido no referencial do
//! próprio corpo, e não no eixo da câmera. Assim vale com a câmera de frente, de lado,
//! mais alta ou mais baixa.
//!
//! Como: o braço é uma corrente de dois ossos de tamanho conhecido (aprendidos com o
//! tempo). Na imagem, cada osso aparece encurtado; o quanto encurtou dá quanto ele
//! entra ou sai da imagem. A rotação do corpo em relação à câmera sai da largura dos
//! ombros comparada à largura de frente, e o lado para onde o nariz aponta. O ponto da
//! mão em 3D é então projetado na direção para onde o corpo olha.
//!
//! Frente ou trás (a raiz tem dois sinais): decide o tamanho da mão na imagem, quando
//! a IA da mão a vê; senão, a continuidade e o fato de o golpe ser para a frente.

use super::paddle::distance;
use super::{Body, L_HIP, L_SHOULDER, NOSE, R_HIP, R_SHOULDER};
use macroquad::math::{vec3, Vec2, Vec3};

/// O tronco (ombros ao quadril) mede cerca de meio metro: é a régua do corpo.
pub const TORSO: f32 = 0.5;
/// Avanço "normal": braço meio estendido. Nele a raquete fica no plano de rebatida.
pub const REACH0: f32 = 0.30;

/// Mão vista pela IA: punho na imagem e o tamanho 3D da mão (alturas de imagem).
#[derive(Clone, Copy, Debug)]
pub struct HandCue {
    pub wrist: Vec2,
    pub size: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Reach {
    /// Largura dos ombros de frente, em troncos.
    shoulders0: f32,
    /// Nariz até o meio dos ombros, em troncos.
    neck0: f32,
    /// Braço e antebraço, em metros.
    upper: f32,
    fore: f32,
    /// Correção do tamanho da mão desta pessoa (mão maior ou menor que a média).
    hand_k: f32,
    /// Profundidade da mão (m, para a câmera) no último quadro, para a continuidade.
    last_z: Option<(f64, f32)>,
    /// Avanço filtrado (m, para a frente do corpo) e sua velocidade (m/s).
    pub reach: f32,
    pub vel: f32,
    pub t: f64,
    /// Corpo girado em relação à câmera, radianos (positivo: olha para a direita da imagem).
    pub yaw: f32,
    /// 0 a 1: quanto confiar no avanço deste quadro.
    pub trust: f32,
    seen: bool,
}

impl Default for Reach {
    fn default() -> Self {
        Reach {
            shoulders0: 0.74,
            neck0: 0.42,
            upper: 0.29,
            fore: 0.26,
            hand_k: 1.0,
            last_z: None,
            reach: REACH0,
            vel: 0.0,
            t: 0.0,
            yaw: 0.0,
            trust: 0.0,
            seen: false,
        }
    }
}

/// Medida de um quadro, antes do filtro.
#[derive(Clone, Copy, Debug)]
pub struct Measure {
    pub reach: f32,
    pub yaw: f32,
    pub trust: f32,
}

impl Reach {
    /// Avanço previsto para o instante `t` (entre uma pose e outra).
    pub fn at(&self, t: f64) -> f32 {
        if !self.seen {
            return REACH0;
        }
        let dt = (t - self.t).clamp(0.0, 0.12) as f32;
        (self.reach + self.vel * dt).clamp(-0.25, 0.75)
    }

    /// `tip`: distância da mão (punho) ao ponto que bate, em metros, na direção do antebraço.
    pub fn update(&mut self, b: &Body, right: bool, hand: Option<HandCue>, tip: f32) -> Option<Measure> {
        if b.t <= self.t {
            return None;
        }
        let m = self.measure(b, right, hand, tip)?;
        // Filtro alfa-beta, com limite físico (~8 m/s) para saltos de medida.
        if self.seen && b.t - self.t < 0.3 {
            let dt = (b.t - self.t) as f32;
            let pred = self.reach + self.vel * dt;
            let g = 0.25 + 0.55 * m.trust;
            let r = (m.reach - pred).clamp(-8.0 * dt, 8.0 * dt);
            self.reach = pred + g * r;
            self.vel = (self.vel + g * 0.6 * r / dt).clamp(-10.0, 10.0);
        } else {
            self.reach = m.reach;
            self.vel = 0.0;
        }
        self.reach = self.reach.clamp(-0.25, 0.75);
        self.t = b.t;
        self.yaw = m.yaw;
        self.trust = m.trust;
        self.seen = true;
        Some(m)
    }

    /// Mede o avanço num quadro (sem filtro).
    pub fn measure(&mut self, b: &Body, right: bool, hand: Option<HandCue>, tip: f32) -> Option<Measure> {
        let (s, e, w) = if right { (R_SHOULDER, super::R_ELBOW, super::R_WRIST) } else { (L_SHOULDER, super::L_ELBOW, super::L_WRIST) };
        if !(b.ok(L_SHOULDER) && b.ok(R_SHOULDER) && b.ok(e) && (b.ok(w) || hand.is_some())) {
            return None;
        }
        let (ls, rs) = (b.j[L_SHOULDER].p, b.j[R_SHOULDER].p);
        let mid = (ls + rs) * 0.5;
        let sw = ls.distance(rs);

        // Régua do corpo que não encolhe quando o corpo gira: o tronco (se o quadril
        // aparece) e o pescoço (nariz aos ombros). Os ombros só servem de piso.
        let hips = (b.ok(L_HIP) && b.ok(R_HIP)).then(|| (b.j[L_HIP].p + b.j[R_HIP].p) * 0.5);
        let neck = b.ok(NOSE).then(|| b.j[NOSE].p.distance(mid));
        let by_sh = sw / self.shoulders0;
        let k = match (hips, neck) {
            // Tronco à vista: é a melhor régua (só encolhe se a pessoa se curvar).
            (Some(h), _) => mid.distance(h).max(by_sh * 0.9),
            (None, Some(n)) => by_sh.max(n / self.neck0 * 0.95),
            (None, None) => by_sh,
        }
        .max(0.02);
        // De frente (nariz no meio dos ombros), aprende as proporções desta pessoa.
        let frontal = b.ok(NOSE) && (b.j[NOSE].p.x - mid.x).abs() < sw * 0.12;
        if frontal {
            if let Some(h) = hips {
                let t = mid.distance(h);
                self.shoulders0 += ((sw / t).clamp(0.55, 1.0) - self.shoulders0) * 0.02;
                if let Some(n) = neck {
                    self.neck0 += ((n / t).clamp(0.25, 0.7) - self.neck0) * 0.02;
                }
            } else if let Some(n) = neck {
                self.neck0 += ((n / by_sh).clamp(0.25, 0.7) - self.neck0) * 0.02;
            }
        }

        // Rotação do corpo: ombros mais estreitos que de frente; o nariz diz para que lado.
        let c = (sw / (self.shoulders0 * k)).clamp(0.0, 1.0);
        let mut yaw = c.acos();
        if b.ok(NOSE) && b.j[NOSE].p.x < mid.x {
            yaw = -yaw;
        }
        // Para onde o corpo olha, no espaço da câmera (x direita, y cima, z para a câmera).
        let fwd = vec3(yaw.sin(), 0.0, yaw.cos());

        // Ossos em metros. Imagem: y para baixo; aqui, y para cima.
        let mpu = TORSO / k;
        let body_d = distance(TORSO, k);
        let flat = |p: Vec2| vec3(p.x * mpu, -p.y * mpu, 0.0);
        // O ombro que joga sai do plano do tronco quando o corpo gira: a linha dos
        // ombros, na câmera, é (cos, 0, -sen) do giro.
        let sh = flat(b.j[s].p) + Vec3::Z * (-(b.j[s].p.x - mid.x) * mpu * yaw.tan());
        let el_img = flat(b.j[e].p) - flat(b.j[s].p);
        let wr_img = flat(hand.map_or(b.j[w].p, |h| h.wrist)) - flat(b.j[s].p);

        // Profundidade da mão pelo tamanho dela, relativa ao ombro (os dois vistos pela
        // mesma câmera: a lente se cancela quase toda).
        let zh = hand.map(|h| body_d - distance(super::hand::HAND_SIZE, h.size) * self.hand_k - sh.z);
        let prev = self.last_z.filter(|l| b.t - l.0 < 0.2).map(|l| l.1);

        // Perspectiva: o que chega perto da câmera aparece maior. Duas passadas: a
        // primeira acha a profundidade, a segunda corrige o tamanho por ela.
        let (mut ze, mut zw) = (0.0f32, 0.0f32);
        let mut out = (Vec3::ZERO, Vec3::ZERO, 0.0f32, 0.0f32, 0.0f32);
        for pass in 0..2 {
            let fe = (body_d - sh.z - ze) / body_d;
            let fw = (body_d - sh.z - zw) / body_d;
            let el = sh + el_img * fe;
            let wr = sh + wr_img * fw;
            let (du, df) = ((el - sh).length(), (wr - el).length());
            if pass == 1 {
                // Ossos: sobe rápido quando vê um mais comprido, desce devagar.
                for (l, d, lo, hi) in [(&mut self.upper, du, 0.22, 0.40), (&mut self.fore, df, 0.20, 0.36)] {
                    *l = if d > *l { *l + (d.min(hi) - *l) * 0.25 } else { *l - 0.0001 };
                    *l = l.clamp(lo, hi);
                }
            }
            let zu = (self.upper * self.upper - du * du).max(0.0).sqrt();
            let zf = (self.fore * self.fore - df * df).max(0.0).sqrt();
            // Osso quase todo de lado: a raiz fica instável (erro pequeno, salto grande).
            let worst = (du / self.upper).max(df / self.fore);
            let arm_trust = (1.0 - (worst - 0.6) / 0.38).clamp(0.15, 1.0);
            // Escolhe os sinais (cada osso para a frente ou para trás da imagem).
            let mut best = (f32::MAX, 0.0, 0.0);
            for su in [1.0f32, -1.0] {
                for sf in [1.0f32, -1.0] {
                    let z = su * zu + sf * zf;
                    let elb = el + Vec3::Z * su * zu;
                    let wri = wr + Vec3::Z * z;
                    let reach = (wri - sh).dot(fwd);
                    let mut cost = 0.0;
                    if let Some(zh) = zh {
                        cost += (z - zh).powi(2) * 4.0;
                    }
                    if let Some(p) = prev {
                        cost += (z - p).powi(2) * if zh.is_some() { 2.0 } else { 0.3 };
                    }
                    // Jogando, o antebraço aponta para a mesa e a mão fica à frente do
                    // corpo: o contrário custa (o tamanho da mão, quando visto, decide).
                    cost += (-(wri - elb).dot(fwd)).max(0.0) * 0.6 + (-(elb - sh).dot(fwd)).max(0.0) * 0.4 + (-reach).max(0.0) * 0.3;
                    if cost < best.0 {
                        best = (cost, su, sf);
                    }
                }
            }
            let (_, su, sf) = best;
            let mut z = su * zu + sf * zf;
            let mut trust = arm_trust;
            if let Some(zh) = zh {
                // Onde o braço está quase de lado, o tamanho da mão manda mais.
                let wh = 0.25 + 0.5 * (1.0 - arm_trust);
                z = z * (1.0 - wh) + zh * wh;
                trust = trust.max(0.6);
                if pass == 1 && arm_trust < 0.3 && (zu + zf) < 0.06 {
                    // Mão no plano do corpo: aprende o tamanho da mão desta pessoa.
                    let hd = distance(super::hand::HAND_SIZE, hand.unwrap().size);
                    self.hand_k += (((body_d - sh.z) / hd).clamp(0.7, 1.4) - self.hand_k) * 0.05;
                }
            }
            ze = su * zu;
            zw = z;
            out = (el + Vec3::Z * ze, wr + Vec3::Z * zw, z, trust, 0.0);
        }
        let (elb, wri, z, trust, _) = out;
        self.last_z = Some((b.t, z));
        let dir = (wri - elb).normalize_or(fwd);
        let point = wri + dir * tip;
        let reach = (point - sh).dot(fwd);
        Some(Measure { reach, yaw, trust })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::{Joint, L_ELBOW, L_WRIST, R_ELBOW, R_WRIST};
    use macroquad::math::{vec2, Mat3};

    /// Corpo 3D de pé (metros, referencial do corpo: x direita, y cima, z para a frente),
    /// mão direita em `hand`, visto por uma câmera a `dist` m, girada `yaw` e um pouco
    /// acima (`pitch`). Devolve a pose 2D e o tamanho aparente da mão.
    fn scene(hand: Vec3, elbow: Vec3, yaw: f32, pitch: f32, dist: f32, t: f64) -> (Body, HandCue) {
        let pts3 = [
            (NOSE, vec3(0.0, 0.25, 0.10)),
            (L_SHOULDER, vec3(-0.19, 0.0, 0.0)),
            (R_SHOULDER, vec3(0.19, 0.0, 0.0)),
            (L_ELBOW, vec3(-0.22, -0.28, 0.02)),
            (L_WRIST, vec3(-0.2, -0.5, 0.15)),
            (L_HIP, vec3(-0.14, -0.5, 0.0)),
            (R_HIP, vec3(0.14, -0.5, 0.0)),
            (R_ELBOW, elbow),
            (R_WRIST, hand),
        ];
        // Corpo de frente para a mesa; a câmera o vê girado de `yaw` e de cima.
        let rot = Mat3::from_rotation_x(pitch) * Mat3::from_rotation_y(yaw);
        let f = 0.5 / 0.42; // mesma lente que o jogo supõe
        let proj = |p: Vec3| {
            let q = rot * p;
            let d = dist - q.z;
            (vec2(0.8 + q.x * f / d, 0.45 - q.y * f / d), d)
        };
        let mut j = [Joint::default(); 17];
        for (i, p) in pts3 {
            j[i] = Joint { p: proj(p).0, conf: 0.9, v: Vec2::ZERO };
        }
        let (wp, d) = proj(hand);
        let size = crate::vision::hand::HAND_SIZE * f / d;
        (Body { j, t }, HandCue { wrist: wp, size })
    }

    /// Mão a `r` m à frente do ombro; cotovelo pela cinemática inversa (0,29 + 0,26 m),
    /// caído para baixo, como o braço de verdade.
    fn arm(r: f32, side: f32, down: f32) -> (Vec3, Vec3) {
        let (l1, l2) = (0.29f32, 0.26f32);
        let sh = vec3(0.19, 0.0, 0.0);
        let hand = sh + vec3(side, -down, r);
        let d = (hand - sh).length().min(l1 + l2 - 1e-3);
        let u = (hand - sh).normalize();
        let a = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d);
        let h = (l1 * l1 - a * a).max(0.0).sqrt();
        let n = (Vec3::NEG_Y - u * u.dot(Vec3::NEG_Y)).normalize_or(Vec3::NEG_Z);
        (hand, sh + u * a + n * h)
    }

    /// Como era antes: só o tamanho da mão, no eixo da câmera.
    fn run_camera(yaw_deg: f32, pitch_deg: f32) -> f32 {
        let mut worst: f32 = 0.0;
        for i in 0..120 {
            let r = 0.02 + 0.45 * (0.5 - 0.5 * (i as f32 * 0.08).cos());
            let (h, e) = arm(r, 0.18, 0.15);
            let (b, cue) = scene(h, e, yaw_deg.to_radians(), pitch_deg.to_radians(), 2.4, 0.0);
            let mid = (b.j[L_SHOULDER].p + b.j[R_SHOULDER].p) * 0.5;
            let k = mid.distance((b.j[L_HIP].p + b.j[R_HIP].p) * 0.5);
            let z = distance(TORSO, k) - distance(crate::vision::hand::HAND_SIZE, cue.size);
            worst = worst.max((z - h.z).abs());
        }
        worst
    }

    fn run(yaw_deg: f32, pitch_deg: f32, with_hand: bool) -> f32 {
        let mut est = Reach::default();
        let mut worst: f32 = 0.0;
        let mut t = 0.0;
        // Aquece: braço estendido de lado (aprende os ossos), depois avança e volta.
        let path: Vec<f32> = (0..40).map(|_| 0.0).chain((0..120).map(|i| 0.02 + 0.45 * (0.5 - 0.5 * (i as f32 * 0.08).cos()))).collect();
        for (i, &r) in path.iter().enumerate() {
            t += 1.0 / 30.0;
            let side = if i < 40 { 0.5 } else { 0.18 };
            let (h, e) = arm(r, side, 0.15);
            let (b, cue) = scene(h, e, yaw_deg.to_radians(), pitch_deg.to_radians(), 2.4, t);
            let m = est.measure(&b, true, with_hand.then_some(cue), 0.0).unwrap();
            if i > 60 {
                let err = (m.reach - h.z).abs();
                worst = worst.max(err);
            }
        }
        worst
    }

    #[test]
    fn avanco_em_varios_angulos() {
        for (yaw, pitch) in [(0.0, 0.0), (25.0, 0.0), (-25.0, 0.0), (40.0, 0.0), (0.0, 15.0), (30.0, 15.0)] {
            let e_hand = run(yaw, pitch, true);
            let e_arm = run(yaw, pitch, false);
            let e_old = run_camera(yaw, pitch);
            println!("câmera girada {yaw:>4}°, de cima {pitch:>3}°: pior erro {:.3} m com a mão, {:.3} m só braço, {:.3} m como era (eixo da câmera)", e_hand, e_arm, e_old);
            assert!(e_hand < 0.09, "com a mão: {e_hand}");
            // Sem a mão, a câmera de cima confunde (o braço para a frente parece descer).
            if pitch == 0.0 {
                assert!(e_arm < 0.15, "só braço: {e_arm}");
            }
        }
    }
}
