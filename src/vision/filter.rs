//! Filtro One-Euro: suaviza parado, quase não atrasa em movimento rápido.
use macroquad::math::Vec2;

#[derive(Clone, Copy)]
pub struct OneEuro {
    min_cutoff: f32,
    beta: f32,
    x: Vec2,
    dx: Vec2,
    t: f64,
    init: bool,
}

fn alpha(cutoff: f32, dt: f32) -> f32 {
    let r = std::f32::consts::TAU * cutoff * dt;
    r / (r + 1.0)
}

impl OneEuro {
    pub const fn new(min_cutoff: f32, beta: f32) -> Self {
        OneEuro { min_cutoff, beta, x: Vec2::ZERO, dx: Vec2::ZERO, t: 0.0, init: false }
    }
    pub fn reset(&mut self) {
        self.init = false;
    }
    pub fn update(&mut self, x: Vec2, t: f64) -> Vec2 {
        let dt = (t - self.t) as f32;
        if !self.init || dt > 0.5 {
            self.init = true;
            self.x = x;
            self.dx = Vec2::ZERO;
            self.t = t;
            return x;
        }
        if dt <= 0.0 {
            return self.x;
        }
        self.t = t;
        self.dx = self.dx.lerp((x - self.x) / dt, alpha(1.0, dt));
        let a = alpha(self.min_cutoff + self.beta * self.dx.length(), dt);
        self.x = self.x.lerp(x, a);
        self.x
    }
}
