//! Partida de padel em duplas. Não sabe nada de câmera nem de tela:
//! recebe `PlayerInput`, avança o tempo e emite `Sfx`.

pub mod court;
pub mod score;
pub mod table;

use court::*;
use macroquad::math::{vec2, vec3, Vec2, Vec3};
use score::{Score, Team, Won};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Easy,
    Normal,
    Hard,
}

impl Level {
    /// Velocidade do tempo de jogo: mais lento também perdoa a latência.
    pub fn pace(self) -> f32 {
        match self { Level::Easy => 0.72, Level::Normal => 0.86, Level::Hard => 1.0 }
    }
    fn error(self) -> f32 {
        match self { Level::Easy => 0.30, Level::Normal => 0.22, Level::Hard => 0.15 }
    }
    fn run(self) -> f32 {
        match self { Level::Easy => 3.3, Level::Normal => 4.2, Level::Hard => 5.2 }
    }
    fn shot_time(self) -> f32 {
        match self { Level::Easy => 1.45, Level::Normal => 1.2, Level::Hard => 1.0 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MoveMode {
    /// Como no Wii: o boneco corre sozinho, você só golpeia.
    Auto,
    /// Seu deslocamento soma com uma ajuda.
    Mixed,
    /// Só seu corpo move o boneco para os lados.
    Free,
}

impl MoveMode {
    fn assist(self) -> f32 {
        match self { MoveMode::Auto => 1.0, MoveMode::Mixed => 0.6, MoveMode::Free => 0.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Swing {
    /// Há quantos segundos (reais) o braço fez o golpe.
    pub age: f32,
    /// Direção, y para cima.
    pub dir: Vec2,
    /// 0 a 1.
    pub power: f32,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct PlayerInput {
    /// Deslocamento lateral do corpo, em metros, desde o centro calibrado.
    pub body_x: f32,
    /// Raquete e mão livre em relação aos ombros, em troncos (y para cima).
    pub racket: Option<Vec2>,
    /// (cotovelo, punho) de cada braço, na mesma medida.
    pub main_arm: Option<(Vec2, Vec2)>,
    pub free_arm: Option<(Vec2, Vec2)>,
    pub swing: Option<Swing>,
    /// Força e direção atualizadas do golpe que já foi avisado.
    pub refine: Option<Swing>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sfx {
    Hit(f32),
    Floor,
    Glass,
    Net,
    Whoosh,
    PointWon,
    PointLost,
    GameWon,
}

#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub p: Vec3,
    pub v: Vec3,
    /// Segundos desde o último golpe (para animar).
    pub swing_t: f32,
    /// Segundos até o próximo golpe planejado.
    pub prep_t: f32,
    /// +1 se a bola vem pela direita do corpo na tela.
    pub side: f32,
    pub cheer: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Serve { wait: f32 },
    Rally,
    Over { wait: f32, won: Won, team: Team },
    Finished { team: Team },
}

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub who: usize,
    pub t: f32,
    pub p: Vec3,
}

pub struct Game {
    pub level: Level,
    pub mode: MoveMode,
    pub right_handed: bool,
    /// Parceiro e adversários sempre são da máquina; com `demo`, o jogador também.
    pub demo: bool,
    /// 1 contra 1: só os jogadores 0 e 2 existem.
    pub singles: bool,
    pub score: Score,
    pub phase: Phase,
    pub players: [Player; 4],
    pub ball: Ball,
    pub trail: VecDeque<Vec3>,
    pub plan: Option<Plan>,
    pub message: String,
    pub sfx: Vec<Sfx>,
    /// Tempo de jogo.
    pub t: f32,
    pub rally_hits: u32,
    /// Qualidade (0-1) do último golpe do jogador e há quanto tempo foi.
    pub last_quality: Option<(f32, f32)>,
    /// Quanto o último golpe adiantou (+) ou atrasou (-), em segundos reais.
    pub timing: Option<f32>,
    last_team: Team,
    bounces: u8,
    serving: bool,
    faults: u8,
    pending: Option<(Swing, f32)>,
    history: VecDeque<(f32, Vec3)>,
    ai_fail: bool,
    acc: f32,
    rng: u64,
}

const REACH: f32 = 1.75;
const HOME_Z: f32 = 6.2;

pub fn team_of(p: usize) -> Team {
    p / 2
}
fn side_z(t: Team) -> f32 {
    if t == 0 { 1.0 } else { -1.0 }
}

impl Game {
    pub fn new(level: Level, mode: MoveMode, games: u8, right_handed: bool, demo: bool, singles: bool, seed: u64) -> Game {
        let pl = Player { p: Vec3::ZERO, v: Vec3::ZERO, swing_t: 9.0, prep_t: 9.0, side: 1.0, cheer: 0.0 };
        let mut g = Game {
            level, mode, right_handed, demo, singles,
            score: Score::new(games, singles),
            phase: Phase::Serve { wait: 1.2 },
            players: [pl; 4],
            ball: Ball::default(),
            trail: VecDeque::new(),
            plan: None,
            message: String::new(),
            sfx: vec![],
            t: 0.0,
            rally_hits: 0,
            last_quality: None,
            timing: None,
            last_team: 0,
            bounces: 0,
            serving: true,
            faults: 0,
            pending: None,
            history: VecDeque::new(),
            ai_fail: false,
            acc: 0.0,
            rng: seed | 1,
        };
        for i in 0..4 {
            g.players[i].p = g.home(i);
        }
        g.start_serve();
        g
    }

    pub fn playing(&self, i: usize) -> bool {
        !self.singles || i % 2 == 0
    }
    fn team(&self, t: Team) -> impl Iterator<Item = usize> {
        let singles = self.singles;
        (t * 2..t * 2 + 2).filter(move |i| !singles || i % 2 == 0)
    }
    /// Sozinho na quadra inteira, corre-se mais.
    fn run_speed(&self) -> f32 {
        self.level.run() * if self.singles { 1.3 } else { 1.0 }
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }
    fn spread(&mut self, a: f32) -> f32 {
        (self.rand() * 2.0 - 1.0) * a
    }

    /// Jogador à direita, parceiro à esquerda; adversários espelhados.
    fn home(&self, i: usize) -> Vec3 {
        if self.singles {
            return vec3(0.0, 0.0, if i < 2 { 6.9 } else { -6.9 });
        }
        [vec3(2.3, 0.0, HOME_Z), vec3(-2.5, 0.0, HOME_Z - 1.6), vec3(-2.4, 0.0, -HOME_Z), vec3(2.4, 0.0, -HOME_Z + 1.4)][i]
    }

    /// x do sacador: "direita" dele, então invertido para quem está do outro lado.
    fn serve_x(&self) -> f32 {
        let s = side_z(team_of(self.score.server()));
        if self.score.right_side() { 2.2 * s } else { -2.2 * s }
    }
    pub fn human_serves(&self) -> bool {
        matches!(self.phase, Phase::Serve { .. }) && self.score.server() == 0 && !self.demo
    }

    fn start_serve(&mut self) {
        let s = self.score.server();
        self.phase = Phase::Serve { wait: if s == 0 && !self.demo { 0.6 } else { 1.6 } };
        self.plan = None;
        self.pending = None;
        self.rally_hits = 0;
        self.trail.clear();
        self.history.clear();
        self.message = if self.human_serves() {
            if self.faults > 0 { "Segundo saque: golpeie!" } else { "Seu saque: golpeie!" }.into()
        } else if self.score.golden() {
            "Ponto de ouro!".into()
        } else {
            String::new()
        };
    }

    /// Onde cada um espera durante a preparação do saque.
    fn station(&self, i: usize) -> Vec3 {
        let mut h = self.home(i);
        if let Phase::Serve { .. } = self.phase {
            let sv = self.score.server();
            let x = self.serve_x();
            if i == sv {
                return vec3(x, 0.0, side_z(team_of(i)) * 7.4);
            }
            if team_of(i) == team_of(sv) {
                h.x = -x.signum() * 2.4;
            } else if self.singles {
                h = vec3(-x.signum() * 2.4, 0.0, side_z(team_of(i)) * 8.2);
            } else if h.x.signum() == -x.signum() {
                h.z = side_z(team_of(i)) * 8.2; // recebedor recua
            }
        }
        h
    }

    // ---------------------------------------------------------------- golpes

    fn launch(&mut self, who: usize, to: Vec3, time: f32, power: f32, clear: bool) {
        let mut from = self.ball.p;
        from.y = from.y.max(0.35);
        self.ball = Ball { p: from, v: aim(from, to, time, clear) };
        self.last_team = team_of(who);
        self.bounces = 0;
        self.rally_hits += 1;
        self.pending = None;
        self.history.clear();
        let pl = &mut self.players[who];
        pl.swing_t = 0.0;
        pl.prep_t = 9.0;
        self.sfx.push(Sfx::Hit(power));
        self.make_plan();
    }

    fn serve(&mut self, who: usize, aim_x: f32, power: f32) {
        let s = side_z(team_of(who));
        let box_x = -self.serve_x().signum();
        let to = vec3(box_x * (2.4 + aim_x * box_x * 1.5).clamp(0.7, 4.3), 0.0, -s * (4.6 + power * 1.4));
        self.serving = true;
        self.phase = Phase::Rally;
        self.message.clear();
        self.ball.p.y = 0.85;
        let t = self.level.shot_time() * (1.12 - 0.22 * power);
        self.launch(who, to, t, power * 0.7, true);
    }

    /// `early` > 0: golpe adiantado, em segundos.
    fn human_hit(&mut self, s: Swing, early: f32) {
        self.serving = false;
        let quality = 1.0 - (early.abs() / 0.40).min(1.0);
        self.last_quality = Some((quality, 0.0));
        self.timing = Some(early / self.level.pace());
        // A direção do braço dá o lado; adiantar abre mais e atrasar segura.
        let x = s.dir.x * 1.9 + s.dir.x.signum() * early.clamp(-0.25, 0.25) * 8.0 + self.spread(0.9 * (1.0 - quality));
        let base = self.level.shot_time();
        let y = self.ball.p.y;
        let (z, time) = if y > 1.7 && s.dir.y < -0.15 && s.power > 0.3 {
            self.message = "Smash!".into();
            (-6.5, base * 0.52)
        } else if s.dir.y > 0.85 {
            self.message = "Lob!".into();
            (-8.2, 1.9)
        } else {
            (-(5.6 + 3.0 * s.power), base * (1.12 - 0.42 * s.power))
        };
        // Só erra sozinho quem bate muito forte e muito fora do tempo.
        let wild = quality < 0.25 && s.power > 0.85;
        let to = vec3(x.clamp(-4.2, 4.2), 0.0, if wild { -12.5 } else { z });
        self.launch(0, to, time, s.power, true);
    }

    fn ai_hit(&mut self, who: usize) {
        self.serving = false;
        let opp = 1 - team_of(who);
        let dir = side_z(opp);
        if self.ai_fail {
            let net = self.rand() < 0.5;
            let x = self.spread(3.0);
            if net {
                self.launch(who, vec3(x, 0.0, dir * 2.0), 0.55, 0.5, false);
                self.ball.v.y = self.ball.v.y.min(0.4);
            } else {
                self.launch(who, vec3(x, 0.0, dir * 13.0), 1.0, 0.7, true);
            }
            return;
        }
        // Mira no espaço livre entre dois candidatos aleatórios.
        let free = |g: &Game, x: f32| {
            g.team(opp).map(|i| (g.players[i].p.x - x).abs()).fold(9.0, f32::min)
        };
        let wide = if self.singles { 3.4 } else { 4.0 };
        let (a, b) = (self.spread(wide), self.spread(wide));
        let x = if (free(self, a) > free(self, b)) == (self.level != Level::Easy) { a } else { b };
        let lob = self.rand() < 0.12;
        let z = dir * if lob { 8.0 } else { 5.0 + self.rand() * 3.4 };
        let smash = self.ball.p.y > 1.8 && !lob;
        let time = if lob { 1.9 } else { self.level.shot_time() * if smash { 0.75 } else { 0.92 + self.rand() * 0.2 } };
        self.launch(who, vec3(x, 0.0, z), time, if smash { 0.9 } else { 0.45 }, true);
    }

    /// Simula a bola adiante e escolhe quem bate, onde e quando.
    fn make_plan(&mut self) {
        let team = 1 - self.last_team;
        let s = side_z(team);
        let mut b = self.ball;
        let mut bounces = self.bounces;
        let mut best: Option<(f32, Plan)> = None;
        let speed = self.run_speed();
        let mut t = 0.0;
        while t < 4.0 {
            for _ in 0..8 {
                match b.step() {
                    Some(Hit::Floor) if b.p.z * s < 0.0 => return self.set_plan(best),
                    Some(Hit::Floor) => bounces += 1,
                    Some(Hit::Wall) if bounces == 0 => return self.set_plan(best),
                    Some(Hit::Out) => return self.set_plan(best),
                    _ => {}
                }
                t += DT;
            }
            if bounces >= 2 {
                break;
            }
            let in_reach = b.p.z * s > 0.5 && (0.35..2.35).contains(&b.p.y);
            if !in_reach || (self.serving && bounces == 0) || t < 0.25 {
                continue;
            }
            for who in self.team(team) {
                let pl = &self.players[who];
                let gap = (vec2(b.p.x - pl.p.x, b.p.z - pl.p.z).length() - 0.75).max(0.0);
                let late = (gap / speed + 0.12 - t).max(0.0);
                // Prefere altura da cintura, depois do quique, sem cruzar o colega.
                let wrong_side = (b.p.x * self.home(who).x < -0.6) as u8 as f32;
                let c = late * 8.0 + (b.p.y - 0.95).abs() * 0.6 + t * 0.35 + gap * 0.12
                    + wrong_side * 0.8 + if bounces == 0 { 0.5 } else { 0.0 };
                if best.as_ref().is_none_or(|(bc, _)| c < *bc) {
                    best = Some((c, Plan { who, t: self.t + t, p: b.p }));
                }
            }
        }
        self.set_plan(best);
    }

    fn set_plan(&mut self, best: Option<(f32, Plan)>) {
        self.plan = best.map(|b| b.1);
        let e = self.level.error() * if self.serving { 0.4 } else { 1.0 };
        // O parceiro erra pouco, para o ponto depender de você.
        let e = match self.plan { Some(Plan { who: 1, .. }) => e * 0.35, _ => e };
        self.ai_fail = self.rand() < e;
        if let Some(p) = self.plan {
            let pl = &mut self.players[p.who];
            pl.side = if p.p.x >= pl.p.x { 1.0 } else { -1.0 };
        }
    }

    // ---------------------------------------------------------------- regras

    fn point(&mut self, team: Team, why: &str) {
        if !matches!(self.phase, Phase::Rally) {
            return;
        }
        self.faults = 0;
        self.plan = None;
        self.pending = None;
        let won = self.score.award(team);
        self.message = match won {
            Won::Point => why.to_string(),
            Won::Game => match (team, self.singles) {
                (0, true) => "Game seu!",
                (0, _) => "Game de vocês!",
                (_, true) => "Game dele",
                _ => "Game deles",
            }.into(),
            Won::Match => String::new(),
        };
        self.sfx.push(match (won, team) {
            (Won::Point, 0) => Sfx::PointWon,
            (Won::Point, _) => Sfx::PointLost,
            (_, 0) => Sfx::GameWon,
            _ => Sfx::PointLost,
        });
        for i in team * 2..team * 2 + 2 {
            self.players[i].cheer = 2.0;
        }
        self.phase = Phase::Over { wait: if won == Won::Point { 2.0 } else { 3.0 }, won, team };
    }

    fn fault(&mut self) {
        self.faults += 1;
        if self.faults >= 2 {
            self.point(1 - self.last_team, "Dupla falta");
        } else {
            self.start_serve();
            if !self.human_serves() {
                self.message = "Falta".into();
            }
        }
    }

    fn on_hit(&mut self, h: Hit) {
        let live = matches!(self.phase, Phase::Rally);
        self.sfx.push(match h {
            Hit::Floor => Sfx::Floor,
            Hit::Wall => Sfx::Glass,
            Hit::Net => Sfx::Net,
            Hit::Out => return if live { self.out() },
        });
        if !live {
            return;
        }
        let (hitter, other) = (self.last_team, 1 - self.last_team);
        match h {
            Hit::Floor => {
                let on_opponent = self.ball.p.z * side_z(other) > 0.0;
                if !on_opponent {
                    if self.bounces > 0 {
                        self.point(hitter, "A bola voltou!");
                    } else if self.serving {
                        self.fault();
                    } else {
                        self.point(other, "Na rede");
                    }
                    return;
                }
                self.bounces += 1;
                if self.serving && self.bounces == 1 {
                    let bx = -self.serve_x().signum();
                    if self.ball.p.z.abs() > SERVICE + BALL_R || self.ball.p.x * bx < -BALL_R {
                        return self.fault();
                    }
                }
                if self.bounces >= 2 {
                    self.point(hitter, if hitter == 0 { "Ponto!" } else { "Dois quiques" });
                }
            }
            Hit::Wall if self.bounces == 0 && self.ball.p.z * side_z(other) > 0.0 => {
                if self.serving { self.fault() } else { self.point(other, "Direto no vidro") }
            }
            _ => {}
        }
    }

    fn out(&mut self) {
        let (hitter, other) = (self.last_team, 1 - self.last_team);
        if self.bounces > 0 {
            self.point(hitter, if hitter == 0 { "Por cima! Golaço!" } else { "Saiu da quadra" });
        } else if self.serving {
            self.fault();
        } else {
            self.point(other, "Fora");
        }
    }

    // ------------------------------------------------------------- atualização

    /// `dt` em segundos reais.
    pub fn update(&mut self, dt: f32, input: &PlayerInput) {
        let dt = dt.min(0.1) * self.level.pace();
        if let Some(q) = &mut self.last_quality {
            q.1 += dt;
        }
        if let Some(s) = input.swing {
            self.sfx.push(Sfx::Whoosh);
            if self.demo {
            } else if self.human_serves() {
                if let Phase::Serve { wait } = self.phase {
                    if wait <= 0.0 {
                        self.serve(0, s.dir.x, s.power);
                    }
                }
            } else {
                self.pending = Some((s, self.t - s.age * self.level.pace()));
            }
        }
        // O aviso sai no começo do golpe; a força chega no pico, ainda a tempo.
        if let (Some(r), Some((s, _))) = (input.refine, &mut self.pending) {
            s.power = s.power.max(r.power);
            s.dir = r.dir;
        }
        self.acc += dt;
        while self.acc >= DT {
            self.acc -= DT;
            self.tick(input);
        }
        self.trail.push_back(self.ball.p);
        while self.trail.len() > 14 {
            self.trail.pop_front();
        }
    }

    fn tick(&mut self, input: &PlayerInput) {
        self.t += DT;
        match &mut self.phase {
            Phase::Serve { wait } => {
                *wait -= DT;
                let ready = *wait <= 0.0;
                let sv = self.score.server();
                let s = side_z(team_of(sv));
                let pl = self.players[sv].p;
                // Quica a bola enquanto espera.
                let y = (self.t * 3.4).sin().abs() * 0.75 + BALL_R;
                self.ball = Ball { p: pl + vec3(0.55 * s, y, -0.35 * s), v: Vec3::ZERO };
                let in_place = (self.station(sv) - pl).length() < 0.3;
                if ready && in_place && !(sv == 0 && !self.demo) {
                    let x = self.spread(1.0);
                    let p = 0.3 + self.rand() * 0.5;
                    self.serve(sv, x, p);
                }
            }
            Phase::Rally => self.ball_tick(),
            Phase::Over { wait, won, team } => {
                *wait -= DT;
                let (done, won, team) = (*wait <= 0.0, *won, *team);
                self.ball_tick();
                if done {
                    if won == Won::Match {
                        self.phase = Phase::Finished { team };
                    } else {
                        self.start_serve();
                    }
                }
            }
            Phase::Finished { team } => {
                let t = *team;
                self.players[t * 2].cheer = 1.0;
                self.players[t * 2 + 1].cheer = 1.0;
            }
        }
        if matches!(self.phase, Phase::Rally) {
            self.try_human();
            self.try_ai();
        }
        self.move_players(input);
    }

    fn ball_tick(&mut self) {
        if let Some(h) = self.ball.step() {
            self.on_hit(h);
        }
        if matches!(self.phase, Phase::Rally) {
            self.history.push_back((self.t, self.ball.p));
            while self.history.len() > 72 {
                self.history.pop_front(); // 0,3 s
            }
        }
    }

    fn reach(&self, p: Vec3) -> bool {
        let me = self.players[0].p;
        vec2(p.x - me.x, p.z - me.z).length() < REACH && p.y < 2.8 && p.z > 0.0
    }

    /// Compensação de latência: o golpe vale se a bola estava ao alcance no
    /// instante em que o braço se moveu, não no instante em que soubemos disso.
    fn try_human(&mut self) {
        let Some((s, t)) = self.pending else { return };
        if self.t - t > 0.45 {
            self.pending = None;
            return;
        }
        if self.last_team == 0 || (self.serving && self.bounces == 0) || self.ball.p.z < 0.3 {
            return;
        }
        let ideal = self.plan.filter(|p| p.who == 0).map_or(self.t, |p| p.t);
        let was_near = self.history.iter().any(|&(ht, p)| ht >= t - 0.02 && self.reach(p));
        // Golpe adiantado: espera a bola chegar perto antes de bater.
        let arrived = self.reach(self.ball.p) && (self.t >= ideal - 0.10 || t < self.t - 0.22);
        let leaving = was_near && !self.reach(self.ball.p);
        if arrived || leaving {
            self.human_hit(s, ideal - t);
        }
    }

    fn try_ai(&mut self) {
        let Some(p) = self.plan else { return };
        let human = p.who == 0 && !self.demo;
        self.players[p.who].prep_t = p.t - self.t;
        if human || self.t < p.t || self.last_team == team_of(p.who) {
            return;
        }
        let me = self.players[p.who].p;
        self.plan = None;
        if vec2(self.ball.p.x - me.x, self.ball.p.z - me.z).length() < 1.35 {
            self.ai_hit(p.who);
        } // senão, não chegou: a bola segue e o ponto acaba nas regras
    }

    fn move_players(&mut self, input: &PlayerInput) {
        for i in 0..4 {
            if !self.playing(i) {
                continue;
            }
            let mut goal = self.station(i);
            let mut speed = self.run_speed();
            if let Some(p) = self.plan.filter(|p| p.who == i) {
                // Fica ao lado da bola, não em cima dela.
                let side = self.players[i].side;
                goal = vec3(p.p.x - side * 0.7, 0.0, p.p.z + side_z(team_of(i)) * 0.35);
            }
            if i == 0 && !self.demo && !matches!(self.phase, Phase::Serve { .. }) {
                let a = self.mode.assist();
                let auto = if self.plan.is_some_and(|p| p.who == 0) { goal.x } else { self.home(0).x };
                let mine = self.home(0).x * (1.0 - a) + input.body_x * if self.singles { 3.2 } else { 2.2 };
                goal.x = if a >= 1.0 { auto } else { auto * a + mine };
                speed = if self.singles { 7.5 } else { 6.5 };
            }
            goal.x = goal.x.clamp(-4.5, 4.5);
            let s = side_z(team_of(i));
            goal.z = s * (goal.z * s).clamp(0.8, 9.4);
            let pl = &mut self.players[i];
            let want = ((goal - pl.p) * 6.0).clamp_length_max(speed);
            pl.v += (want - pl.v) * (DT * 12.0);
            pl.p += pl.v * DT;
            pl.swing_t += DT;
            pl.cheer = (pl.cheer - DT).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A máquina joga partidas inteiras contra si mesma: não pode travar nem
    /// produzir posições inválidas, e os dois lados devem conseguir pontuar.
    #[test]
    fn partidas_completas() {
        for (lv, seed, singles) in [(Level::Easy, 3, false), (Level::Normal, 77, false), (Level::Hard, 991, false), (Level::Easy, 5, true), (Level::Normal, 8, true), (Level::Hard, 13, true)] {
            let mut g = Game::new(lv, MoveMode::Auto, 3, true, true, singles, seed * 7919);
            let (mut pts, mut hits, mut n, mut faults) = ([0u32; 2], 0, 0, 0);
            let mut was = false;
            while !matches!(g.phase, Phase::Finished { .. }) {
                g.update(1.0 / 60.0, &PlayerInput::default());
                n += 1;
                assert!(n < 60 * 60 * 40, "partida infinita {lv:?}");
                assert!(g.ball.p.is_finite() && g.players.iter().all(|p| p.p.is_finite()));
                assert!(!singles || g.plan.is_none_or(|p| p.who % 2 == 0), "parceiro jogou no 1v1");
                let over = matches!(g.phase, Phase::Over { .. });
                if let (true, false, Phase::Over { team, .. }) = (over, was, g.phase) {
                    pts[team] += 1;
                    hits += g.rally_hits;
                    faults += (g.message == "Dupla falta") as u32;
                }
                was = over;
            }
            let total = pts[0] + pts[1];
            println!("{lv:?} 1v1={singles}: {pts:?}, {:.1} golpes/ponto, {:.1} min", hits as f32 / total as f32, n as f32 / 3600.0);
            assert!(pts[0] > 0 && pts[1] > 0 && hits / total >= 3, "trocas curtas demais");
            assert!(faults * 5 <= total, "{faults} duplas faltas");
        }
    }

    /// Um humano simulado: golpeia perto da hora certa, com erro e latência.
    fn human(jitter: f32, age: f32, singles: bool) -> (u32, u32) {
        let mut g = Game::new(Level::Normal, MoveMode::Auto, 6, true, false, singles, 4242);
        let (mut due, mut hit) = (0, 0);
        let mut armed: Option<f32> = None;
        let mut seed = 1u32;
        for _ in 0..60 * 600 {
            let mut inp = PlayerInput::default();
            if g.human_serves() {
                inp.swing = Some(Swing { age: 0.0, dir: vec2(0.3, 0.2), power: 0.5 });
            }
            match g.plan {
                Some(p) if p.who == 0 && armed != Some(p.t) => {
                    if g.t >= p.t + age * 0.86 + jitter * ((seed % 3) as f32 - 1.0) {
                        inp.swing = Some(Swing { age, dir: vec2(-0.5, 0.3), power: 0.5 });
                        armed = Some(p.t);
                        seed = seed.wrapping_mul(1103515245).wrapping_add(12345) >> 3;
                        due += 1;
                    }
                }
                _ => {}
            }
            let before = g.rally_hits;
            g.update(1.0 / 60.0, &inp);
            hit += (inp.swing.is_some() && armed.is_some() && g.last_quality.is_some_and(|q| q.1 < 0.02) || g.rally_hits > before && g.last_quality.is_some_and(|q| q.1 < 0.02)) as u32;
            if matches!(g.phase, Phase::Finished { .. }) {
                break;
            }
        }
        (due, hit)
    }

    #[test]
    fn humano_acerta_mesmo_com_latencia() {
        for (j, a, one) in [(0.0, 0.0, false), (0.08, 0.10, false), (0.12, 0.15, false), (0.08, 0.10, true)] {
            let (due, hit) = human(j, a, one);
            println!("erro {j}s, latência {a}s: {hit}/{due}");
            assert!(due > 20 && hit as f32 >= due as f32 * 0.9, "{hit}/{due}");
        }
    }

    #[test]
    fn sem_golpe_perde_o_ponto() {
        let mut g = Game::new(Level::Easy, MoveMode::Auto, 1, true, false, false, 5);
        g.update(1.0, &PlayerInput::default());
        for _ in 0..60 {
            g.update(1.0 / 60.0, &PlayerInput::default());
        }
        assert!(g.human_serves(), "o saque espera o jogador");
    }
}
