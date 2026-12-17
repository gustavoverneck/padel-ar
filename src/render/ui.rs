//! Interface 2D: painéis brancos arredondados, texto grande para ler de longe.

use macroquad::prelude::*;

pub const INK: Color = Color::new(0.16, 0.27, 0.42, 1.0);
pub const SOFT: Color = Color::new(0.42, 0.52, 0.64, 1.0);
pub const BLUE: Color = Color::new(0.10, 0.62, 0.90, 1.0);
pub const GREEN: Color = Color::new(0.22, 0.74, 0.40, 1.0);
pub const ORANGE: Color = Color::new(0.98, 0.56, 0.16, 1.0);
pub const PANEL: Color = Color::new(1.0, 1.0, 1.0, 0.94);

pub struct Ui {
    pub font: Font,
}

/// Unidade: 1 = um pixel numa tela de 720 linhas.
pub fn u() -> f32 {
    (screen_height() / 720.0).min(screen_width() / 1100.0)
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let n = 8;
    let mut vs = vec![Vertex::new(x + w * 0.5, y + h * 0.5, 0.0, 0.0, 0.0, c)];
    for (cx, cy, a0) in [(x + w - r, y + h - r, 0.0f32), (x + r, y + h - r, 90.0), (x + r, y + r, 180.0), (x + w - r, y + r, 270.0)] {
        for i in 0..=n {
            let a = (a0 + 90.0 * i as f32 / n as f32).to_radians();
            vs.push(Vertex::new(cx + r * a.cos(), cy + r * a.sin(), 0.0, 0.0, 0.0, c));
        }
    }
    let m = vs.len() as u16 - 1;
    let indices = (1..=m).flat_map(|i| [0, i, if i == m { 1 } else { i + 1 }]).collect();
    draw_mesh(&Mesh { vertices: vs, indices, texture: None });
}

impl Ui {
    pub fn new() -> Ui {
        let font = load_ttf_font_from_bytes(include_bytes!("../../assets/VarelaRound.ttf")).expect("fonte embutida");
        Ui { font }
    }

    /// `ax`: 0 = esquerda, 0.5 = centro, 1 = direita. `y` é a linha de base.
    pub fn text(&self, s: &str, x: f32, y: f32, size: f32, ax: f32, c: Color) {
        let px = (size * u()).max(8.0) as u16;
        let w = if ax == 0.0 { 0.0 } else { measure_text(s, Some(&self.font), px, 1.0).width };
        draw_text_ex(s, x - w * ax, y, TextParams { font: Some(&self.font), font_size: px, color: c, ..Default::default() });
    }

    /// Mensagem grande com contorno, legível sobre a quadra.
    pub fn banner(&self, s: &str, y: f32, size: f32, c: Color) {
        let x = screen_width() * 0.5;
        let o = size * 0.055 * u();
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7)] {
            self.text(s, x + dx * o, y + dy * o, size, 0.5, WHITE);
        }
        self.text(s, x, y, size, 0.5, c);
    }

    pub fn panel(&self, x: f32, y: f32, w: f32, h: f32) {
        let k = u();
        rounded(x, y + 4.0 * k, w, h, 22.0 * k, Color::new(0.1, 0.25, 0.45, 0.18));
        rounded(x, y, w, h, 22.0 * k, PANEL);
    }
}
