//! Todos os sons são sintetizados na inicialização: nenhum arquivo de áudio.

use crate::game::Sfx;
use macroquad::audio::{load_sound_from_bytes, play_sound, stop_sound, PlaySoundParams, Sound};
use std::f32::consts::TAU;

const SR: u32 = 22050;

struct Rng(u32);
impl Rng {
    fn noise(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn synth(secs: f32, mut f: impl FnMut(f32, &mut Rng) -> f32) -> Vec<f32> {
    let mut r = Rng(0x9E37_79B9);
    (0..(secs * SR as f32) as usize).map(|i| f(i as f32 / SR as f32, &mut r)).collect()
}

fn wav(s: &[f32]) -> Vec<u8> {
    let n = s.len() as u32 * 2;
    let mut o = Vec::with_capacity(44 + n as usize);
    o.extend(b"RIFF");
    o.extend((36 + n).to_le_bytes());
    o.extend(b"WAVEfmt ");
    o.extend(16u32.to_le_bytes());
    o.extend(1u16.to_le_bytes());
    o.extend(1u16.to_le_bytes());
    o.extend(SR.to_le_bytes());
    o.extend((SR * 2).to_le_bytes());
    o.extend(2u16.to_le_bytes());
    o.extend(16u16.to_le_bytes());
    o.extend(b"data");
    o.extend(n.to_le_bytes());
    for v in s {
        o.extend(((v.clamp(-1.0, 1.0) * 32000.0) as i16).to_le_bytes());
    }
    o
}

fn note(n: i32) -> f32 {
    440.0 * 2f32.powf((n - 69) as f32 / 12.0)
}

/// Marimba simples: fundamental + quarto harmônico que some rápido.
fn mallet(t: f32, hz: f32) -> f32 {
    if t < 0.0 {
        return 0.0;
    }
    let a = (t * 200.0).min(1.0);
    a * ((TAU * hz * t).sin() * (-t * 6.0).exp() + 0.35 * (TAU * hz * 4.0 * t).sin() * (-t * 18.0).exp())
}

fn jingle(notes: &[(f32, i32)], len: f32) -> Vec<f32> {
    synth(len, |t, _| notes.iter().map(|&(s, n)| mallet(t - s, note(n))).sum::<f32>() * 0.32)
}

fn clap(len: f32, vol: f32) -> Vec<f32> {
    let mut lp = 0.0;
    synth(len, move |t, r| {
        let n = r.noise();
        lp += (n - lp) * 0.35;
        let crackle = if r.noise() > 0.93 { n } else { 0.0 };
        let env = (t * 8.0).min(1.0) * ((len - t) / len).max(0.0);
        (lp * 0.35 + crackle * 0.8) * env * vol
    })
}

fn mix(mut a: Vec<f32>, b: Vec<f32>) -> Vec<f32> {
    a.resize(a.len().max(b.len()), 0.0);
    a.iter_mut().zip(b).for_each(|(x, y)| *x += y);
    a
}

/// Música de menu original: 8 compassos, em laço.
fn music() -> Vec<f32> {
    let beat = 60.0 / 104.0;
    let chords = [[60, 64, 67, 71], [57, 60, 64, 67], [62, 65, 69, 72], [55, 59, 62, 65]];
    let tune: [i32; 32] = [
        76, 0, 79, 0, 74, 76, 0, 72, 0, 71, 72, 0, 69, 0, 0, 67, 77, 0, 76, 0, 74, 0, 72, 74, 0, 71, 0, 74, 79, 0, 0, 0,
    ];
    let len = beat * 16.0;
    let mut ev: Vec<(f32, f32, f32)> = vec![];
    for b in 0..16 {
        let c = chords[b / 4];
        let t = b as f32 * beat;
        if b % 2 == 0 {
            ev.push((t, note(c[0] - 12), 0.9));
        }
        ev.push((t + beat * 0.5, note(c[1]), 0.28));
        ev.push((t + beat * 0.5, note(c[2 + b % 2]), 0.28));
    }
    for (i, &n) in tune.iter().enumerate() {
        if n > 0 {
            ev.push((i as f32 * beat * 0.5, note(n), 0.55));
        }
    }
    synth(len, |t, _| {
        ev.iter().map(|&(s, f, v)| {
            // A cauda do fim volta no começo, para o laço não ter emenda.
            let d = (t - s).rem_euclid(len);
            if d < 1.0 { mallet(d, f) * v } else { 0.0 }
        }).sum::<f32>() * 0.3
    })
}

pub struct Audio {
    hit: Sound,
    floor: Sound,
    glass: Sound,
    net: Sound,
    whoosh: Sound,
    won: Sound,
    lost: Sound,
    game: Sound,
    pub click: Sound,
    pub ok: Sound,
    music: Sound,
    playing: bool,
    pub muted: bool,
}

async fn load(s: Vec<f32>) -> Sound {
    load_sound_from_bytes(&wav(&s)).await.expect("som sintetizado é um WAV válido")
}

impl Audio {
    pub async fn new() -> Audio {
        Audio {
            hit: load(synth(0.16, |t, r| {
                let f = 520.0 - 900.0 * t;
                (TAU * f * t).sin() * (-t * 38.0).exp() * 0.9 + r.noise() * (-t * 160.0).exp() * 0.7
            })).await,
            floor: load(synth(0.12, |t, r| (TAU * (190.0 - 500.0 * t) * t).sin() * (-t * 42.0).exp() * 0.7 + r.noise() * (-t * 220.0).exp() * 0.25)).await,
            glass: load(synth(0.35, |t, r| {
                let m = (TAU * 1180.0 * t).sin() + 0.6 * (TAU * 1873.0 * t).sin() + 0.4 * (TAU * 2710.0 * t).sin();
                m * (-t * 22.0).exp() * 0.28 + (TAU * 140.0 * t).sin() * (-t * 30.0).exp() * 0.5 + r.noise() * (-t * 260.0).exp() * 0.3
            })).await,
            net: load(synth(0.25, |t, r| r.noise() * (-t * 20.0).exp() * 0.35 * (TAU * 60.0 * t).sin().abs())).await,
            whoosh: load({
                let mut lp = 0.0;
                synth(0.22, move |t, r| {
                    let e = (t / 0.22 * std::f32::consts::PI).sin();
                    lp += (r.noise() - lp) * (0.08 + 0.3 * e);
                    lp * e * 0.5
                })
            }).await,
            won: load(mix(jingle(&[(0.0, 72), (0.1, 76), (0.2, 79), (0.32, 84)], 1.0), clap(1.8, 0.5))).await,
            lost: load(jingle(&[(0.0, 67), (0.14, 63), (0.3, 60)], 0.9)).await,
            game: load(mix(
                jingle(&[(0.0, 72), (0.12, 76), (0.24, 79), (0.36, 84), (0.54, 83), (0.66, 84), (0.8, 88), (0.8, 79)], 1.9),
                clap(2.8, 0.8),
            )).await,
            click: load(jingle(&[(0.0, 88)], 0.15)).await,
            ok: load(jingle(&[(0.0, 79), (0.08, 84)], 0.5)).await,
            music: load(music()).await,
            playing: false,
            muted: false,
        }
    }

    pub fn one(&self, s: &Sound, volume: f32) {
        if !self.muted {
            play_sound(s, PlaySoundParams { looped: false, volume });
        }
    }

    pub fn play(&self, e: Sfx) {
        match e {
            Sfx::Hit(p) => self.one(&self.hit, 0.55 + 0.45 * p),
            Sfx::Floor => self.one(&self.floor, 0.5),
            Sfx::Glass => self.one(&self.glass, 0.55),
            Sfx::Net => self.one(&self.net, 0.7),
            Sfx::Whoosh => self.one(&self.whoosh, 0.5),
            Sfx::PointWon => self.one(&self.won, 0.6),
            Sfx::PointLost => self.one(&self.lost, 0.55),
            Sfx::GameWon => self.one(&self.game, 0.7),
        }
    }

    pub fn set_music(&mut self, on: bool) {
        let on = on && !self.muted;
        if on != self.playing {
            self.playing = on;
            if on {
                play_sound(&self.music, PlaySoundParams { looped: true, volume: 0.32 });
            } else {
                stop_sound(&self.music);
            }
        }
    }
}
