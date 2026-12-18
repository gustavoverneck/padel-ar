//! Reconhece o golpe pelo movimento da raquete em relação aos ombros.
//!
//! Levar o braço para trás também é rápido. O que separa golpe de preparação é de
//! onde o movimento SAI: golpe sai de uma posição armada (raquete aberta, cruzada,
//! baixa ou alta) e volta para o centro. Saindo do centro, só conta se for muito rápido.

use super::RacketObs;
use macroquad::math::{vec2, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct SwingEvent {
    /// Golpes com o mesmo número são o mesmo movimento, com a força atualizada.
    pub id: u32,
    pub t: f64,
    /// Direção unitária, y para CIMA.
    pub dir: Vec2,
    /// Maior velocidade até agora, em troncos por segundo.
    pub speed: f32,
}

#[derive(Default)]
pub struct SwingDetector {
    last: Option<(f64, Vec2, bool)>,
    start: Vec2,
    vel: Vec2,
    shoulders: Option<Vec2>,
    fired: Option<SwingEvent>,
    /// O último disparo saiu de posição armada?
    fired_cocked: bool,
    /// Este movimento já disparou; espera parar ou inverter.
    spent: bool,
    count: u32,
}

/// Posição armada e movimento de volta ao centro. `p` em troncos, y para baixo.
fn cocked(p: Vec2, d: Vec2, hand: f32) -> bool {
    let x = p.x * hand;
    let dx = d.x * hand;
    (x > 0.80 && dx < -0.4) || (x < -0.30 && dx > 0.4) || (p.y > 0.60 && d.y < -0.5) || (p.y < -0.55 && d.y > 0.4)
}

impl SwingDetector {
    /// Troncos por segundo (1 tronco ~ meio metro).
    pub const SOFT: f32 = 3.8;
    const FLICK: f32 = 7.5;
    const REST: f32 = 1.7;

    pub fn update(&mut self, r: &RacketObs, shoulders: Option<Vec2>, scale: f32, right: bool) -> Option<SwingEvent> {
        // Relativo aos ombros: andar para o lado não é golpe.
        let sh = match (shoulders, self.shoulders) {
            (Some(n), Some(o)) => o.lerp(n, 0.5),
            (Some(n), None) => n,
            (None, Some(o)) => o,
            _ => return None,
        };
        self.shoulders = Some(sh);
        let p = (r.p - sh) / scale.max(0.03);
        let (t0, p0, by) = self.last.replace((r.t, p, r.by_color))?;
        let dt = (r.t - t0) as f32;
        if by != r.by_color || !(0.001..0.25).contains(&dt) {
            // Trocou a origem da medida (cor x pulso): o salto não é movimento.
            self.vel = Vec2::ZERO;
            self.start = p;
            return None;
        }
        let v = (p - p0) / dt;
        let speed = v.length();
        if speed > super::racket::MAX_SPEED {
            self.vel = Vec2::ZERO; // impossível para um braço: erro de rastreamento
            self.start = p;
            return None;
        }
        let dir = v.normalize_or_zero();
        if speed < Self::REST || self.vel.dot(v) < 0.0 {
            self.start = p0;
            self.spent = false;
        }
        self.vel = v;
        let up = vec2(dir.x, -dir.y);

        // Golpe em andamento: só atualiza a força.
        if let (true, Some(f)) = (self.spent, &mut self.fired) {
            if r.t - f.t < 0.14 && speed > f.speed {
                f.speed = speed;
                f.dir = (f.dir + up).normalize_or_zero();
                return Some(*f);
            }
            return None;
        }
        let since = self.fired.map_or(9.0, |f| r.t - f.t);
        let ready = cocked(self.start, dir, if right { 1.0 } else { -1.0 });
        // Depois de um golpe de verdade, o braço volta à posição: não conta.
        let recovering = self.fired_cocked && since < 1.0;
        let need = if ready && !recovering { Self::SOFT } else { Self::FLICK };
        let moved = p.distance(self.start);
        if speed < need || moved < 0.22 || since < if recovering { 0.40 } else { 0.10 } {
            return None;
        }
        self.count += 1;
        self.spent = true;
        self.fired_cocked = ready;
        self.fired = Some(SwingEvent { id: self.count, t: r.t, dir: up, speed });
        self.fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(path: impl Fn(f32) -> Vec2, secs: f32, fps: f32) -> Vec<SwingEvent> {
        let mut d = SwingDetector::default();
        let (sh, s) = (vec2(0.66, 0.4), 0.25);
        let mut v: Vec<SwingEvent> = vec![];
        for i in 0..(secs * fps) as usize {
            let t = i as f32 / fps;
            let r = RacketObs { p: sh + path(t) * s, v: Vec2::ZERO, t: t as f64, by_color: true, shape: None };
            if let Some(e) = d.update(&r, Some(sh), s, true) {
                if v.last().is_none_or(|l| l.id != e.id) {
                    v.push(e);
                }
            }
        }
        v
    }
    #[test]
    fn andar_e_tremer_nao_sao_golpes() {
        assert!(feed(|t| vec2(0.5 + (t * 9.0).sin() * 0.10, 0.2 + (t * 7.0).cos() * 0.1), 4.0, 30.0).is_empty());
    }
    #[test]
    fn abrir_o_braco_nao_e_golpe_e_fechar_e() {
        let path = |t: f32| if t < 1.0 { vec2(0.4, 0.2) } else if t < 1.3 { vec2(0.4 + (t - 1.0) * 3.5, 0.2) } else if t < 1.5 { vec2(1.45, 0.2) } else { vec2((1.45 - (t - 1.5) * 8.0).max(-0.8), 0.1) };
        for fps in [20.0, 30.0, 60.0] {
            let v = feed(path, 2.4, fps);
            assert_eq!(v.len(), 1, "{fps} fps: {v:?}");
            assert!(v[0].dir.x < -0.9 && v[0].t > 1.5);
        }
    }
}
