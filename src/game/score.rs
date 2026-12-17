//! Placar: 15/30/40 com ponto de ouro, games e partida. Também decide de onde se saca.

/// 0 = jogador e parceiro, 1 = adversários.
pub type Team = usize;

#[derive(Clone, Debug)]
pub struct Score {
    pub points: [u8; 2],
    pub games: [u8; 2],
    pub target: u8,
    /// Ordem de saque: jogador, adversário, parceiro, adversário.
    turn: usize,
    singles: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Won {
    Point,
    Game,
    Match,
}

impl Score {
    pub fn new(target: u8, singles: bool) -> Self {
        Score { points: [0; 2], games: [0; 2], target, turn: 0, singles }
    }
    pub fn server(&self) -> usize {
        if self.singles { [0, 2][self.turn % 2] } else { [0, 2, 1, 3][self.turn % 4] }
    }
    pub fn award(&mut self, t: Team) -> Won {
        self.points[t] += 1;
        if self.points[t] < 4 {
            return Won::Point;
        }
        self.points = [0; 2];
        self.games[t] += 1;
        self.turn += 1;
        if self.games[t] >= self.target { Won::Match } else { Won::Game }
    }
    /// Saca do lado direito nos pontos pares, do esquerdo nos ímpares.
    pub fn right_side(&self) -> bool {
        (self.points[0] + self.points[1]) % 2 == 0
    }
    pub fn golden(&self) -> bool {
        self.points == [3, 3]
    }
    pub fn label(&self, t: Team) -> &'static str {
        ["0", "15", "30", "40"][self.points[t].min(3) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn game_e_partida() {
        let mut s = Score::new(2, false);
        for _ in 0..3 {
            assert_eq!(s.award(0), Won::Point);
            s.award(1);
        }
        assert!(s.golden());
        assert_eq!(s.award(0), Won::Game);
        assert_eq!((s.points, s.games, s.server()), ([0, 0], [1, 0], 2));
        (0..3).for_each(|_| assert_eq!(s.award(0), Won::Point));
        assert_eq!(s.award(0), Won::Match);
    }
}
