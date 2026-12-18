//! Malha imediata com luz calculada por vértice na CPU. Sem shaders próprios:
//! funciona em qualquer vídeo integrado com OpenGL antigo.

use macroquad::models::{draw_mesh, Mesh, Vertex};
use macroquad::prelude::*;

const MAX_V: usize = 9000;

#[derive(Default)]
pub struct Builder {
    parts: Vec<Mesh>,
    used: usize,
    /// false = cor chapada (sombras, vidro, marcas).
    unlit: bool,
}

fn empty() -> Mesh {
    Mesh { vertices: Vec::with_capacity(MAX_V), indices: Vec::with_capacity(MAX_V * 3), texture: None }
}

fn shade(c: Color, n: Vec3) -> Color {
    const SUN: Vec3 = vec3(0.38, 0.80, 0.46);
    let d = n.dot(SUN);
    // Luz macia que dá a volta no objeto, com ambiente azulado vindo do céu.
    let k = 0.60 + 0.46 * (d * 0.5 + 0.5).powi(2) + 0.06 * n.y;
    Color::new((c.r * k).min(1.0), (c.g * k * 1.005).min(1.0), (c.b * k * 1.03).min(1.0), c.a)
}

impl Builder {
    pub fn unlit() -> Builder {
        Builder { unlit: true, ..Default::default() }
    }

    pub fn clear(&mut self) {
        self.parts.iter_mut().for_each(|m| {
            m.vertices.clear();
            m.indices.clear();
        });
        self.used = 0;
    }

    pub fn draw(&self) {
        self.parts.iter().filter(|m| !m.indices.is_empty()).for_each(draw_mesh);
    }

    fn part(&mut self, need: usize) -> &mut Mesh {
        if self.parts.is_empty() {
            self.parts.push(empty());
        }
        if self.parts[self.used].vertices.len() + need > MAX_V {
            self.used += 1;
            if self.used == self.parts.len() {
                self.parts.push(empty());
            }
        }
        &mut self.parts[self.used]
    }

    fn v(&self, p: Vec3, n: Vec3, c: Color) -> Vertex {
        Vertex::new2(p, Vec2::ZERO, if self.unlit { c } else { shade(c, n) })
    }

    pub fn quad(&mut self, q: [Vec3; 4], n: Vec3, c: Color) {
        let vs = q.map(|p| self.v(p, n, c));
        let m = self.part(4);
        let b = m.vertices.len() as u16;
        m.vertices.extend(vs);
        m.indices.extend([b, b + 1, b + 2, b, b + 2, b + 3]);
    }

    /// Parede vertical de céu com degradê, sem luz.
    pub fn gradient(&mut self, w: f32, y0: f32, y1: f32, z: f32, low: Color, high: Color) {
        let (a, top) = (w * 0.5, 60.0);
        let v = |x, y, c| Vertex::new(x, y, z, 0.0, 0.0, c);
        let vs = [v(-a, y0, low), v(a, y0, low), v(-a, y1, high), v(a, y1, high), v(-a, top, high), v(a, top, high)];
        let m = self.part(6);
        let b = m.vertices.len() as u16;
        m.vertices.extend(vs);
        m.indices.extend([0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4].map(|i| b + i));
    }

    /// Retângulo no chão.
    pub fn floor(&mut self, x: f32, z: f32, w: f32, l: f32, y: f32, c: Color) {
        let (a, b) = (w * 0.5, l * 0.5);
        self.quad([vec3(x - a, y, z - b), vec3(x + a, y, z - b), vec3(x + a, y, z + b), vec3(x - a, y, z + b)], Vec3::Y, c);
    }

    pub fn cube(&mut self, p: Vec3, s: Vec3, c: Color) {
        let h = s * 0.5;
        for (n, u, v) in [(Vec3::X, Vec3::Y, Vec3::Z), (Vec3::Y, Vec3::Z, Vec3::X), (Vec3::Z, Vec3::X, Vec3::Y)] {
            for sg in [1.0, -1.0] {
                let o = p + n * h * sg;
                let (u, v) = (u * h, v * h);
                self.quad([o - u - v, o + u - v, o + u + v, o - u + v], n * sg, c);
            }
        }
    }

    /// Elipsoide com eixos já multiplicados pelos raios.
    pub fn ball(&mut self, p: Vec3, ax: [Vec3; 3], c: Color, seg: usize) {
        let rings = (seg / 2).max(3);
        let inv = ax.map(|a| a / a.length_squared().max(1e-9));
        let mut vs = Vec::with_capacity((rings + 1) * (seg + 1));
        for i in 0..=rings {
            let (sp, cp) = (std::f32::consts::PI * i as f32 / rings as f32).sin_cos();
            for j in 0..=seg {
                let (st, ct) = (std::f32::consts::TAU * j as f32 / seg as f32).sin_cos();
                let l = vec3(sp * ct, cp, sp * st);
                let q = p + ax[0] * l.x + ax[1] * l.y + ax[2] * l.z;
                let n = (inv[0] * l.x + inv[1] * l.y + inv[2] * l.z).normalize_or_zero();
                vs.push(self.v(q, n, c));
            }
        }
        self.grid(vs, rings, seg);
    }

    pub fn sphere(&mut self, p: Vec3, r: f32, c: Color, seg: usize) {
        self.ball(p, [Vec3::X * r, Vec3::Y * r, Vec3::Z * r], c, seg);
    }

    fn grid(&mut self, vs: Vec<Vertex>, rows: usize, cols: usize) {
        let m = self.part(vs.len());
        let b = m.vertices.len() as u16;
        m.vertices.extend(vs);
        let w = cols as u16 + 1;
        for i in 0..rows as u16 {
            for j in 0..cols as u16 {
                let a = b + i * w + j;
                m.indices.extend([a, a + 1, a + w, a + 1, a + w + 1, a + w]);
            }
        }
    }

    /// Cone/cilindro entre dois pontos, com seção elíptica `flat` (1 = redonda).
    pub fn tube(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32, c: Color, seg: usize) {
        let d = (b - a).normalize_or_zero();
        let u = if d.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }.cross(d).normalize_or_zero();
        let v = d.cross(u);
        let mut vs = Vec::with_capacity(2 * (seg + 1));
        for (p, r) in [(a, ra), (b, rb)] {
            for j in 0..=seg {
                let (s, k) = (std::f32::consts::TAU * j as f32 / seg as f32).sin_cos();
                let n = u * k + v * s;
                vs.push(self.v(p + n * r, n, c));
            }
        }
        self.grid(vs, 1, seg);
    }

    /// Membro arredondado: tubo com esferas nas pontas.
    pub fn limb(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32, c: Color, seg: usize) {
        self.tube(a, b, ra, rb, c, seg);
        self.sphere(a, ra, c, seg);
        self.sphere(b, rb, c, seg);
    }

    /// Disco (leque) no plano u,v; `edge` é a cor na borda, para degradê.
    pub fn disc(&mut self, p: Vec3, u: Vec3, v: Vec3, c: Color, edge: Color, seg: usize) {
        let n = u.cross(v).normalize_or_zero();
        let mut vs = vec![self.v(p, n, c)];
        for j in 0..=seg {
            let (s, k) = (std::f32::consts::TAU * j as f32 / seg as f32).sin_cos();
            vs.push(self.v(p + u * k + v * s, n, edge));
        }
        let m = self.part(vs.len());
        let b = m.vertices.len() as u16;
        m.vertices.extend(vs);
        for j in 1..=seg as u16 {
            m.indices.extend([b, b + j, b + j + 1]);
        }
    }

    /// Anel no plano dos eixos unitários `u` e `v`.
    pub fn ring_plane(&mut self, p: Vec3, u: Vec3, v: Vec3, r: f32, w: f32, c: Color, seg: usize) {
        let n = u.cross(v);
        let mut vs = Vec::with_capacity(2 * (seg + 1));
        for rr in [r, r + w] {
            for j in 0..=seg {
                let (s, k) = (std::f32::consts::TAU * j as f32 / seg as f32).sin_cos();
                vs.push(self.v(p + (u * k + v * s) * rr, n, c));
            }
        }
        self.grid(vs, 1, seg);
    }

    /// Anel no chão.
    pub fn ring(&mut self, p: Vec3, r: f32, w: f32, c: Color, seg: usize) {
        let mut vs = Vec::with_capacity(2 * (seg + 1));
        for rr in [r, r + w] {
            for j in 0..=seg {
                let (s, k) = (std::f32::consts::TAU * j as f32 / seg as f32).sin_cos();
                vs.push(self.v(p + vec3(k * rr, 0.0, s * rr), Vec3::Y, c));
            }
        }
        self.grid(vs, 1, seg);
    }
}
