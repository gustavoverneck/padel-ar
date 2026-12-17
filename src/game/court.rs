//! Medidas oficiais da quadra de padel e física da bola.
//! Eixos: x = largura, y = altura, z = comprimento (jogador em z > 0, rede em z = 0).

use macroquad::math::{vec3, Vec3};

pub const HALF_W: f32 = 5.0;
pub const HALF_L: f32 = 10.0;
pub const SERVICE: f32 = 6.95;
pub const NET_H: f32 = 0.90;
pub const BACK_H: f32 = 4.0;
pub const SIDE_H: f32 = 3.0;
/// Trecho da parede lateral, junto ao fundo, que é mais alto e de vidro.
pub const SIDE_TALL: f32 = 6.0;
pub const BALL_R: f32 = 0.085; // maior que a real, para enxergar no projetor
pub const G: f32 = 9.81;
pub const DT: f32 = 1.0 / 240.0;

const REST_FLOOR: f32 = 0.74;
const REST_WALL: f32 = 0.70;
const FRICTION: f32 = 0.86;

#[derive(Clone, Copy, Debug, Default)]
pub struct Ball {
    pub p: Vec3,
    pub v: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Floor,
    Wall,
    Net,
    /// Passou por cima das paredes.
    Out,
}

pub fn side_height(z: f32) -> f32 {
    if z.abs() > SIDE_TALL { BACK_H } else { SIDE_H }
}

impl Ball {
    /// Avança um passo fixo. Devolve no máximo uma colisão.
    pub fn step(&mut self) -> Option<Hit> {
        let old = self.p;
        self.v.y -= G * DT;
        self.p += self.v * DT;
        if self.p.y < BALL_R && self.v.y < 0.0 {
            self.p.y = BALL_R;
            self.v.y = -self.v.y * REST_FLOOR;
            self.v.x *= FRICTION;
            self.v.z *= FRICTION;
            return Some(Hit::Floor);
        }
        let outside = self.p.x.abs() > HALF_W + 0.3 || self.p.z.abs() > HALF_L + 0.3;
        if outside {
            return Some(Hit::Out);
        }
        if old.z * self.p.z <= 0.0 && old.z != self.p.z && self.p.y < NET_H + BALL_R * 0.5 {
            let s = if old.z > 0.0 { 1.0 } else { -1.0 };
            self.p.z = s * (BALL_R + 0.01);
            self.v.z = -self.v.z * 0.12;
            self.v.x *= 0.4;
            self.v.y *= 0.5;
            return Some(Hit::Net);
        }
        let lx = HALF_W - BALL_R;
        if self.p.x.abs() > lx && old.x.abs() <= lx && self.p.y < side_height(self.p.z) {
            self.p.x = lx * self.p.x.signum();
            self.v.x *= -REST_WALL;
            self.v.z *= 0.92;
            return Some(Hit::Wall);
        }
        let lz = HALF_L - BALL_R;
        if self.p.z.abs() > lz && old.z.abs() <= lz && self.p.y < BACK_H {
            self.p.z = lz * self.p.z.signum();
            self.v.z *= -REST_WALL;
            self.v.x *= 0.92;
            return Some(Hit::Wall);
        }
        None
    }
}

/// Velocidade para ir de `from` até o chão em `to` gastando `time` segundos.
/// Se a bola não passaria da rede, aumenta o tempo (arco mais alto) até passar.
pub fn aim(from: Vec3, to: Vec3, mut time: f32, clear_net: bool) -> Vec3 {
    loop {
        let d = to - from;
        let v = vec3(d.x / time, (d.y + BALL_R + 0.5 * G * time * time) / time, d.z / time);
        if !clear_net || from.z * to.z >= 0.0 || time > 3.0 {
            return v;
        }
        let tn = -from.z / v.z;
        let y = from.y + v.y * tn - 0.5 * G * tn * tn;
        if y > NET_H + 0.30 {
            return v;
        }
        time += 0.03;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mira_cai_no_alvo_e_passa_a_rede() {
        for (fx, fz, tx, tz, t) in [(2.0, 9.0, -3.0, -8.0, 0.8), (-4.0, 1.5, 4.0, -3.0, 0.5), (0.0, -9.0, 1.0, 6.0, 1.2)] {
            let from = vec3(fx, 0.9, fz);
            let mut b = Ball { p: from, v: aim(from, vec3(tx, 0.0, tz), t, true) };
            let hit = (0..2000).find_map(|_| b.step()).unwrap();
            assert_eq!(hit, Hit::Floor, "de {from}");
            assert!((b.p.x - tx).abs() < 0.15 && (b.p.z - tz).abs() < 0.2, "caiu em {}", b.p);
        }
    }

    #[test]
    fn vidro_devolve_a_bola() {
        let mut b = Ball { p: vec3(0.0, 1.0, 8.0), v: vec3(0.0, 3.0, 12.0) };
        assert_eq!((0..300).find_map(|_| b.step()), Some(Hit::Wall));
        assert!(b.v.z < 0.0);
    }

    #[test]
    fn por_cima_da_parede_sai() {
        let mut b = Ball { p: vec3(0.0, 4.5, 9.0), v: vec3(0.0, 5.0, 12.0) };
        assert_eq!((0..300).find_map(|_| b.step()), Some(Hit::Out));
    }

    #[test]
    fn rede_segura_bola_baixa() {
        let mut b = Ball { p: vec3(0.0, 0.5, 2.0), v: vec3(0.0, 1.0, -12.0) };
        assert_eq!((0..300).find_map(|_| b.step()), Some(Hit::Net));
        assert!(b.p.z > 0.0);
    }
}
