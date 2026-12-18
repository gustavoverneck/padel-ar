//! Cena do pingue-pongue: câmera parada atrás de você, mesa, adversário e a sua raquete.

use super::mesh::Builder;
use super::{rgb, Scene};
use crate::game::table::{self as tt, Phase, TableGame};
use crate::game::{Level, Player};
use macroquad::prelude::*;

pub const EYE: Vec3 = vec3(0.0, 1.85, 3.1);

fn build() -> Builder {
    let mut m = Builder::default();
    m.floor(0.0, -4.0, 40.0, 40.0, 0.0, rgb(214, 162, 116));
    m.floor(0.0, -0.6, 5.6, 9.4, 0.004, rgb(70, 104, 178));
    // Paredes e faixa colorida.
    m.cube(vec3(0.0, 3.5, -8.5), vec3(20.0, 7.0, 0.2), rgb(238, 242, 250));
    m.cube(vec3(0.0, 1.0, -8.35), vec3(20.0, 0.5, 0.05), rgb(250, 168, 60));
    for s in [-1.0, 1.0] {
        m.cube(vec3(s * 7.0, 3.5, -2.0), vec3(0.2, 7.0, 13.0), rgb(228, 234, 246));
    }
    // Placas baixas em volta da área.
    let board = rgb(42, 66, 134);
    m.cube(vec3(0.0, 0.36, -5.3), vec3(5.6, 0.72, 0.04), board);
    for s in [-1.0, 1.0] {
        m.cube(vec3(s * 2.8, 0.36, -1.9), vec3(0.04, 0.72, 6.8), board);
    }
    // Arquibancada com público parado.
    let tops = [rgb(245, 110, 100), rgb(255, 205, 90), rgb(110, 190, 250), rgb(150, 220, 130), rgb(245, 245, 250), rgb(200, 140, 230)];
    let skins = [rgb(248, 206, 170), rgb(176, 120, 82), rgb(250, 214, 184), rgb(218, 164, 120)];
    let mut r = 99u32;
    let mut rnd = move || {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        (r >> 16) as f32 / 65535.0
    };
    for i in 0..4 {
        let (y, z) = (0.25 + 0.55 * i as f32, -6.2 - 0.6 * i as f32);
        m.cube(vec3(0.0, y - 0.25, z), vec3(11.0, 0.5, 0.6), if i % 2 == 0 { rgb(236, 240, 246) } else { rgb(214, 224, 238) });
        for k in 0..16 {
            if rnd() < 0.25 {
                continue;
            }
            let p = vec3(-5.0 + k as f32 * 0.66 + rnd() * 0.2, y, z);
            m.tube(p, p + vec3(0.0, 0.4, 0.0), 0.19, 0.12, tops[(rnd() * 5.99) as usize], 6);
            m.sphere(p + vec3(0.0, 0.55, 0.0), 0.16, skins[(rnd() * 3.99) as usize], 8);
        }
    }
    // Mesa.
    let (w, l) = (tt::HALF_W * 2.0, tt::HALF_L * 2.0);
    m.cube(vec3(0.0, tt::TOP - 0.0125, 0.0), vec3(w, 0.025, l), rgb(30, 92, 172));
    let line = rgb(250, 250, 252);
    let y = tt::TOP + 0.001;
    for s in [-1.0, 1.0] {
        m.floor(s * (tt::HALF_W - 0.01), 0.0, 0.02, l, y, line);
        m.floor(0.0, s * (tt::HALF_L - 0.01), w, 0.02, y, line);
    }
    m.floor(0.0, 0.0, 0.006, l, y, line);
    let leg = rgb(60, 64, 78);
    for (x, z) in [(-0.62, -1.1), (0.62, -1.1), (-0.62, 1.1), (0.62, 1.1)] {
        m.tube(vec3(x, 0.0, z), vec3(x, tt::TOP - 0.03, z), 0.03, 0.03, leg, 8);
    }
    m.cube(vec3(0.0, tt::TOP - 0.06, 0.0), vec3(w - 0.2, 0.05, l - 0.3), rgb(50, 54, 66));
    // Rede: faixa branca e postes; a malha transparente vai por quadro.
    let nw = w + 0.30;
    m.cube(vec3(0.0, tt::TOP + tt::NET - 0.01, 0.0), vec3(nw, 0.02, 0.008), line);
    for s in [-1.0, 1.0] {
        m.cube(vec3(s * nw * 0.5, tt::TOP + tt::NET * 0.5, 0.0), vec3(0.025, tt::NET, 0.03), leg);
    }
    m
}

impl Scene {
    /// `paddle`: sua raquete (posição no plano, normal da face, avanço do braço em m).
    pub fn draw_table(&mut self, g: &TableGame, paddle: Option<(Vec2, Vec3, f32)>, dt: f32, detail: bool, target: Option<RenderTarget>) {
        if self.table_still.is_none() {
            self.table_still = Some(build());
        }
        self.opaque.clear();
        self.clear.clear();

        // Adversário: mão da raquete no x combinado, de frente para você.
        let ai = g.ai;
        let pl = Player {
            p: vec3(ai.x + 0.42, 0.0, -2.12),
            v: vec3(ai.vx, 0.0, 0.0),
            swing_t: ai.swing_t,
            prep_t: ai.prep_t,
            side: ai.side,
            cheer: ai.cheer,
        };
        self.paddle_style = true;
        self.character(pl, 2, g.t, true, None, dt, detail);
        self.paddle_style = false;

        let b = g.live.ball.p;
        self.opaque.sphere(b, 0.03, rgb(255, 250, 238), 12);
        let on_table = b.x.abs() <= tt::HALF_W && b.z.abs() <= tt::HALF_L && b.y >= tt::TOP;
        let base = if on_table { tt::TOP + 0.003 } else { 0.006 };
        let k = (1.0 - (b.y - base) / 1.2).clamp(0.25, 1.0);
        let c = Color::new(0.02, 0.08, 0.2, 0.55 * k);
        self.clear.disc(vec3(b.x, base, b.z), Vec3::X * 0.035, Vec3::Z * 0.035, c, c, 12);
        if g.live.ball.v.length() > 3.0 {
            let side = (EYE - b).cross(g.live.ball.v).normalize_or_zero();
            let n = g.trail.len();
            for i in 1..n {
                let (p, q) = (g.trail[i - 1], g.trail[i]);
                if p.distance(q) > 0.5 {
                    continue;
                }
                let f = i as f32 / n as f32;
                let w = side * 0.02 * f;
                self.clear.quad([p - w, p + w, q + w, q - w], Vec3::Y, Color::new(1.0, 1.0, 0.9, 0.45 * f * f));
            }
        }
        let nw = tt::HALF_W + 0.15;
        let net = Color::new(0.10, 0.16, 0.30, 0.38);
        self.clear.quad([vec3(-nw, tt::TOP, 0.0), vec3(nw, tt::TOP, 0.0), vec3(nw, tt::TOP + tt::NET, 0.0), vec3(-nw, tt::TOP + tt::NET, 0.0)], Vec3::Z, net);

        // Ajuda: o círculo mostra onde a bola vai passar pela sua raquete, na
        // profundidade em que a raquete está agora.
        let zp = paddle.map_or(tt::PLANE, |q| tt::paddle_plane(q.2));
        let cross = g.cross_at(zp).map(|(t, p)| (t, p)).or(g.crossing.map(|c| (c.0, c.1)));
        if let (Phase::Rally, Some((t, p)), 1) = (g.phase, cross, g.live.hitter) {
            let left = (t - g.t) / 0.85;
            let show = match g.level { Level::Easy => 1.0, Level::Normal => 0.45, Level::Hard => 0.0 };
            if left < show && left > -0.05 {
                let a = (1.0 - left / show.max(0.01)).clamp(0.2, 1.0);
                let c = Color::new(1.0, 0.92, 0.2, 0.85 * a);
                self.clear.ring_plane(vec3(p.x, p.y, p.z), Vec3::X, Vec3::Y, g.radius, 0.012, c, 32);
            }
        }

        if let Some((pp, n, reach)) = paddle {
            // A raquete fica na profundidade do seu braço: a mesma que a física usa.
            let o = vec3(pp.x, pp.y, tt::paddle_plane(reach));
            // Sombra logo abaixo (na mesa ou no chão): é ela que mostra a profundidade.
            let over = o.x.abs() <= tt::HALF_W && o.z <= tt::HALF_L;
            let ground = if over { tt::TOP + 0.004 } else { 0.006 };
            let k = (1.0 - (o.y - ground) / 1.6).clamp(0.3, 1.0);
            let sc = Color::new(0.02, 0.06, 0.18, 0.45 * k);
            self.clear.disc(vec3(o.x, ground, o.z), Vec3::X * g.radius, Vec3::Z * g.radius * 0.45, sc, sc, 20);
            // Bola e raquete na mesma profundidade: um traço liga as duas sombras.
            let b = g.live.ball.p;
            if g.live.hitter == 1 && (b.z - o.z).abs() < 0.25 && b.distance(o) < 0.8 {
                let lc = Color::new(1.0, 0.95, 0.4, 0.5 * (1.0 - (b.z - o.z).abs() / 0.25));
                let gb = if b.x.abs() <= tt::HALF_W && b.z <= tt::HALF_L { tt::TOP + 0.005 } else { 0.007 };
                let (a1, a2) = (vec3(o.x, ground + 0.001, o.z), vec3(b.x, gb, b.z));
                let w = (a2 - a1).cross(Vec3::Y).normalize_or_zero() * 0.006;
                self.clear.quad([a1 - w, a1 + w, a2 + w, a2 - w], Vec3::Y, lc);
            }
            // Eixos da face inclinada: a raquete na tela mostra o ângulo que a câmera mediu.
            let fu = n.cross(Vec3::Y).normalize_or(Vec3::X);
            let fu = if fu.x < 0.0 { -fu } else { fu };
            let fv = fu.cross(n).normalize_or(Vec3::Y);
            let fv = if fv.y < 0.0 { -fv } else { fv };
            let r = g.radius;
            let hit = g.contact.filter(|c| c.age < 0.15);
            let mut face = self.racket_color;
            face.a = 0.55;
            let rim = Color::new(0.93, 0.80, 0.60, 0.8);
            if hit.is_some() {
                self.clear.ring_plane(o, fu, fv, r + 0.01, 0.02, Color::new(1.0, 1.0, 1.0, 0.9), 32);
            }
            let wood = Color::new(0.70, 0.50, 0.32, 0.9);
            self.clear.quad(
                [o - fv * r * 0.9 - fu * 0.018, o - fv * r * 0.9 + fu * 0.018, o - fv * (r + 0.10) + fu * 0.03 - n * 0.06, o - fv * (r + 0.10) - fu * 0.006 - n * 0.06],
                Vec3::Z,
                wood,
            );
            self.clear.ring_plane(o, fu, fv, r - 0.006, 0.008, rim, 32);
            self.clear.disc(o, fu * (r - 0.006), fv * (r - 0.006), face, face, 28);
        }

        set_camera(&Camera3D {
            position: EYE,
            target: vec3(0.0, 0.72, -0.9),
            up: Vec3::Y,
            fovy: 50f32.to_radians(),
            z_near: 0.2,
            z_far: 60.0,
            render_target: target,
            ..Default::default()
        });
        if let Some(s) = &self.table_still {
            s.draw();
        }
        self.opaque.draw();
        self.clear.draw();
        set_default_camera();
    }
}
