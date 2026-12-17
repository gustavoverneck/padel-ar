//! Segue a raquete pela cor da borracha, em toda imagem da câmera.
//!
//! A cor é comparada em cromaticidade (r,g normalizados), então sombra e brilho
//! mudam pouco o resultado. Custa uma passada na imagem de 320x240.

use super::{Body, Calib, Frame, RacketObs, L_ELBOW, L_WRIST, R_ELBOW, R_WRIST};
use macroquad::math::{vec2, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct ColorModel {
    /// Direção da cor a partir do cinza, no plano (r, g).
    pub d: Vec2,
    len2: f32,
}

fn chroma(p: &[u8]) -> Option<Vec2> {
    let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
    let s = r + g + b;
    // Escuro demais: a cor é só ruído.
    (s > 70.0).then(|| vec2(r / s - 1.0 / 3.0, g / s - 1.0 / 3.0))
}

impl ColorModel {
    /// Aprende a cor no círculo de calibração. `Err` explica o que corrigir.
    pub fn learn(f: &Frame, center: Vec2, radius: f32) -> Result<ColorModel, &'static str> {
        let (cx, cy, r) = (center.x * f.h as f32, center.y * f.h as f32, radius * f.h as f32);
        let mut v: Vec<Vec2> = Vec::new();
        for y in (cy - r).max(0.0) as usize..((cy + r) as usize).min(f.h) {
            for x in (cx - r).max(0.0) as usize..((cx + r) as usize).min(f.w) {
                if vec2(x as f32 - cx, y as f32 - cy).length() < r {
                    if let Some(c) = chroma(&f.rgb[(y * f.w + x) * 3..]) {
                        v.push(c);
                    }
                }
            }
        }
        if v.len() < 20 {
            return Err("Muito escuro: use o lado colorido e acenda uma luz");
        }
        let med = |k: fn(&Vec2) -> f32| {
            let mut a: Vec<f32> = v.iter().map(k).collect();
            a.sort_by(f32::total_cmp);
            a[a.len() / 2]
        };
        let d = vec2(med(|c| c.x), med(|c| c.y));
        if d.length() < 0.13 {
            return Err("Mostre o lado colorido da raquete no círculo");
        }
        let m = ColorModel { d, len2: d.length_squared() };
        let inside = v.iter().filter(|c| m.matches_c(**c)).count();
        if inside * 10 < v.len() * 6 {
            return Err("Encha o círculo com a raquete");
        }
        Ok(m)
    }

    #[inline]
    fn matches_c(&self, c: Vec2) -> bool {
        let proj = c.dot(self.d) / self.len2;
        // Perpendicular pequeno = mesmo matiz. Limite 0.55 tolera borrão de
        // movimento e ainda separa borracha vermelha de pele (~0.3).
        (0.55..1.9).contains(&proj) && (c - self.d * proj).length_squared() < 0.0036
    }

    /// Fração da imagem que tem a cor da raquete (avisa sobre roupa/parede iguais).
    pub fn coverage(&self, f: &Frame) -> f32 {
        let n = f.rgb.chunks_exact(3).filter(|p| chroma(p).is_some_and(|c| self.matches_c(c))).count();
        n as f32 / (f.w * f.h) as f32
    }
}

const CELL: usize = 8;

#[derive(Default)]
pub struct RacketTracker {
    last: Option<RacketObs>,
    cells: Vec<u16>,
    mask: Vec<bool>,
}

impl RacketTracker {
    pub fn update(&mut self, f: &Frame, body: Option<&Body>, cal: &Calib) -> Option<RacketObs> {
        let wrist = body.and_then(|b| forearm_tip(b, cal.right_handed));
        let scale = body.map_or(cal.scale, |b| b.scale());
        let found = cal.color.and_then(|m| self.blob(f, &m, wrist, scale));
        let (p, by_color) = match (found, wrist) {
            (Some(p), _) => (p, true),
            (None, Some(w)) => {
                // Um ou dois quadros sem cor: confia na inércia, não pula pro pulso.
                if let Some(l) = self.last.filter(|l| l.by_color && f.t - l.t < 0.10) {
                    return Some(l);
                }
                (w, false)
            }
            _ => {
                self.last = self.last.filter(|l| f.t - l.t < 0.15);
                return self.last;
            }
        };
        let v = match self.last {
            // Velocidade só entre medidas da mesma origem; trocar de origem não é golpe.
            Some(l) if l.by_color == by_color && f.t > l.t => {
                if !by_color && p == l.p {
                    return Some(l); // pose ainda não trouxe dado novo
                }
                let raw = (p - l.p) / (f.t - l.t) as f32;
                l.v.lerp(raw, 0.7)
            }
            _ => Vec2::ZERO,
        };
        self.last = Some(RacketObs { p, v, t: f.t, by_color });
        self.last
    }

    fn blob(&mut self, f: &Frame, m: &ColorModel, wrist: Option<Vec2>, scale: f32) -> Option<Vec2> {
        let (cw, ch) = (f.w.div_ceil(CELL), f.h.div_ceil(CELL));
        self.cells.clear();
        self.cells.resize(cw * ch, 0);
        self.mask.clear();
        self.mask.resize(f.w * f.h, false);
        for y in 0..f.h {
            let row = &f.rgb[y * f.w * 3..(y + 1) * f.w * 3];
            for (x, px) in row.chunks_exact(3).enumerate() {
                // Descarta cinza com inteiros antes de fazer contas em ponto flutuante.
                let mx = px[0].max(px[1]).max(px[2]);
                let mn = px[0].min(px[1]).min(px[2]);
                if mx - mn < 18 {
                    continue;
                }
                if chroma(px).is_some_and(|c| m.matches_c(c)) {
                    self.cells[(y / CELL) * cw + x / CELL] += 1;
                    self.mask[y * f.w + x] = true;
                }
            }
        }
        // Onde esperamos a raquete: previsão pela velocidade, senão perto da mão.
        let pred = self
            .last
            .filter(|l| l.by_color && f.t - l.t < 0.25)
            .map(|l| l.p + l.v * (f.t - l.t) as f32);
        let h = f.h as f32;
        let mut best = (0.0f32, Vec2::ZERO);
        for cy in 0..ch {
            for cx in 0..cw {
                if self.cells[cy * cw + cx] < 10 {
                    continue;
                }
                let mut n = 0u32;
                for yy in cy.saturating_sub(1)..(cy + 2).min(ch) {
                    for xx in cx.saturating_sub(1)..(cx + 2).min(cw) {
                        n += self.cells[yy * cw + xx] as u32;
                    }
                }
                let c = vec2((cx as f32 + 0.5) * CELL as f32, (cy as f32 + 0.5) * CELL as f32) / h;
                let near = |q: Vec2, r: f32| (-(c - q).length_squared() / (r * r)).exp();
                let mut s = n as f32;
                if let Some(q) = pred {
                    s *= 0.15 + near(q, scale);
                }
                if let Some(q) = wrist {
                    s *= 0.10 + near(q, scale * 1.6);
                }
                if s > best.0 {
                    best = (s, c);
                }
            }
        }
        if best.0 <= 0.0 {
            return None;
        }
        // Centroide fino: três passos de mean-shift na máscara.
        let r = (scale * 0.35).clamp(0.04, 0.14) * h;
        let mut c = best.1 * h;
        let mut count = 0u32;
        for _ in 0..3 {
            let (mut sx, mut sy) = (0u64, 0u64);
            count = 0;
            for y in (c.y - r).max(0.0) as usize..((c.y + r) as usize + 1).min(f.h) {
                for x in (c.x - r).max(0.0) as usize..((c.x + r) as usize + 1).min(f.w) {
                    if self.mask[y * f.w + x] {
                        sx += x as u64;
                        sy += y as u64;
                        count += 1;
                    }
                }
            }
            if count == 0 {
                return None;
            }
            c = vec2(sx as f32, sy as f32) / count as f32;
        }
        (count >= 14).then_some(c / h)
    }
}

/// Estimativa da raquete só pelo braço: prolonga o antebraço.
pub fn forearm_tip(b: &Body, right: bool) -> Option<Vec2> {
    let (e, w) = if right { (R_ELBOW, R_WRIST) } else { (L_ELBOW, L_WRIST) };
    if !b.ok(w) {
        return None;
    }
    let wp = b.j[w].p;
    Some(if b.ok(e) { wp + (wp - b.j[e].p).clamp_length_max(b.scale()) * 0.5 } else { wp })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn scene(p: Vec2, t: f64) -> Frame {
        let (w, h) = (320, 240);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let q = vec2(x as f32, y as f32) / h as f32;
                let n = ((x * 7 + y * 13) % 17) as u8;
                let c = if q.distance(p) < 0.05 {
                    [185, 35, 40] // borracha
                } else if q.distance(vec2(0.66, 0.3)) < 0.09 {
                    [205, 150, 125] // rosto
                } else {
                    [120, 118, 110]
                };
                for k in 0..3 {
                    rgb[(y * w + x) * 3 + k] = c[k] + n;
                }
            }
        }
        Frame { w, h, rgb, t }
    }

    #[test]
    fn aprende_e_segue_a_raquete() {
        let m = ColorModel::learn(&scene(vec2(0.9, 0.5), 0.0), vec2(0.9, 0.5), 0.045).unwrap();
        let cal = Calib { color: Some(m), ..Default::default() };
        let mut tr = RacketTracker::default();
        for i in 0..60 {
            let t = i as f64 / 60.0;
            let p = vec2(0.3 + 0.7 * t as f32, 0.5 + 0.2 * (t as f32 * 5.0).sin());
            let o = tr.update(&scene(p, t), None, &cal).unwrap();
            assert!(o.p.distance(p) < 0.01, "quadro {i}: {:?} x {p:?}", o.p);
            if i > 5 {
                assert!((o.v.x - 0.7).abs() < 0.25, "vel {:?}", o.v);
            }
        }
    }

    #[test]
    fn recusa_cor_neutra_e_pele() {
        let f = scene(vec2(0.9, 0.5), 0.0);
        assert!(ColorModel::learn(&f, vec2(0.2, 0.8), 0.045).is_err());
        assert!(ColorModel::learn(&f, vec2(0.66, 0.3), 0.045).is_err());
    }
}
