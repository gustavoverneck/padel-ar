//! Raquete em 3D a partir da mancha de cor.
//!
//! - Inclinação: a face redonda inclinada vira elipse; menor/maior = cos(ângulo).
//! - Avanço: a raquete cresce na imagem quando se aproxima da câmera.
//!
//! Limite de uma câmera só: face "aberta 20°" e "fechada 20°" dão a mesma elipse.
//! O sentido vem do movimento: golpe para baixo fecha a face; nos outros casos ela
//! abre, ou vira para o lado do golpe.

use super::RacketObs;
use macroquad::math::{vec2, vec3, Vec2, Vec3};

/// Diâmetro típico da borracha, em metros.
const FACE: f32 = 0.15;
/// tan(metade do campo de visão vertical) de uma webcam comum (~45°).
const TAN_HALF: f32 = 0.42;
/// Abaixo disto a elipse é ruído do sensor, não inclinação.
const MIN_TILT: f32 = 0.20;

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
}

impl PaddleEstimator {
    /// Mão: face virtual levemente aberta; o movimento decide o resto.
    const HAND_TILT: f32 = 0.30;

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

    /// `scale`: tronco em alturas de imagem (~0,5 m).
    pub fn update(&mut self, o: &RacketObs, scale: f32) -> Paddle3 {
        let speed = o.v.length() / scale.max(0.03);
        if let Some(s) = o.shape {
            let (mut major, mut minor, axis) = s.axes();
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
            } else if self.have {
                // Rápida: o borrão estica a mancha na direção do movimento, mas a
                // largura transversal continua valendo. Desconta o achatamento já conhecido.
                let u = vec2(-o.v.y, o.v.x).normalize_or_zero();
                let e1 = vec2(-self.squash.y, self.squash.x);
                let f = (u.dot(e1).powi(2) + (self.ratio * u.dot(self.squash)).powi(2)).sqrt().max(0.3);
                self.diam += (s.width(u) / f - self.diam) * 0.6;
            }
        }
        // Distância à câmera pelo tamanho aparente; o que importa é a variação.
        let mut out = Paddle3 { t: o.t, ..Default::default() };
        if self.have && self.diam > 0.005 {
            let real = if self.hand { 0.09 } else { FACE };
            let dist = real / (self.diam * 2.0 * TAN_HALF);
            if let Some((t0, d0)) = self.last.filter(|l| o.t > l.0 && o.t - l.0 < 0.2) {
                let v = ((d0 - dist) / (o.t - t0) as f32).clamp(-12.0, 12.0);
                self.forward += (v - self.forward) * 0.5;
            } else {
                self.forward = 0.0;
            }
            self.last = Some((o.t, dist));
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
            out.forward = self.forward;
            out.axis = a;
        }
        out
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
