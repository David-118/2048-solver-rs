use core::fmt;
use std::{
    fmt::{Debug, Display},
    pin::Pin,
    sync::Arc,
    time::SystemTime,
};

use rand::RngExt;

use tokio::task::JoinSet;

use crate::bitwise_helpers::unpack_col;

#[derive(Clone, Copy, PartialEq)]
struct GameState(u64);

impl fmt::Debug for GameState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04x} {:04x} {:04x} {:04x}",
            self.get_row_bits(0),
            self.get_row_bits(1),
            self.get_row_bits(2),
            self.get_row_bits(3)
        )
    }
}

#[derive(Debug)]
/// Stores cached information to make moves more efficently
struct GameEngine {
    row_left_table: [u16; 65536],
    row_right_table: [u16; 65536],
    col_up_table: [u64; 65536],
    col_down_table: [u64; 65536],
    score_table: [f64; 65536],
}

#[derive(Clone, Copy, PartialEq, Debug)]
/// Represents possible moves that could be made in a game
enum Direction {
    Up,
    Down,
    Left,
    Right,
    EndGame,
}

#[derive(PartialEq)]
/// Reposent a possible cell in a 2048 game.
struct Pos(i32, i32);

impl Pos {
    /// Convert a position to a 1d index in a u64 bit integer
    ///
    /// The unit for the index returns is nibbles.
    ///
    /// (0, 0) -> the top left corner or least signfcant nibble in the u64
    /// (0, 3) -> the top right corner
    /// (3, 0) -> the bottom left corner
    /// (3, 3) -> the bottom right corner or most signficant nibble in the u64
    fn to_index(&self) -> u64 {
        let Pos(row, col) = self;
        if !self.is_valid() {
            panic!("turned invalid pos into value");
        }
        (*row * 4 + *col) as u64
    }

    /// Checks if a position is in a 2048 grid.
    fn is_valid(&self) -> bool {
        let Pos(row, col) = self;
        *row >= 0 && *row < 4 && *col >= 0 && *col < 4
    }
}

impl Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pos({},{})", self.0, self.1)
    }
}

// Low Level Implmentations for game state
// Most function interact directily with the
// bits in the game state
impl GameState {
    /// Get just the bits represting a single row of the grid
    fn get_row_bits(self, row: i32) -> u64 {
        let GameState(raw_state) = self;
        (raw_state >> (16 * row)) & 0xFFFF
    }

    /// Set the rank of a tile to a given rank and offset (in nibbles)
    fn set_tile_rank(self, rank: u64, offset: u64) -> Self {
        let GameState(mut state) = self;
        state &= !(0xf << (offset * 4));
        state |= (rank & 0xf) << (offset * 4);

        return GameState(state);
    }

    /// Get the rank stored in a given nibble, given the offset
    fn get_tile_rank(self, offset: u64) -> u64 {
        let GameState(state) = self;
        return (state >> offset * 4) & 0xf;
    }

    /// Get a string representing the tile, given offest in nibbles
    ///     * return is always 5 characters and right aligned
    ///     * For rank 0 a '-' character is returned
    ///     * For all over ranks 2<sup>(rank of tile)</sup> is returned
    fn get_tile_string(self, offset: u64) -> String {
        let rank = self.get_tile_rank(offset);
        if rank == 0 {
            return String::from("    -");
        } else {
            format!("{:5}", 1 << self.get_tile_rank(offset))
        }
    }

    /// Count the number of empty cells in a given grid
    fn count_emptys(self) -> u64 {
        let GameState(mut raw_state) = self;

        // An empty grid (16 empty cells) would register as 0 empty cells due to an overflow
        if raw_state == 0 {
            return 16u64;
        }

        raw_state |= (raw_state >> 2) & 0x3333333333333333u64;
        raw_state |= raw_state >> 1;
        // At this stage if any nibble in non zero the last bit will be 1
        raw_state = !raw_state & 0x1111111111111111u64;
        // We only care about the last bit, other bits will create problem later
        // No each nibble is ethier:
        //  * 0001 if it is zero
        //  * or 0000 if it is not zero.

        raw_state += raw_state >> 32;
        raw_state += raw_state >> 16;
        raw_state += raw_state >> 8;
        raw_state += raw_state >> 4;
        // This results in adding every nibble together within the last nibble of raw state
        // hence counting up to 15 cells container zero.

        raw_state & 0xf
    }

    /// Transpose the 2048 grid
    /// i.e.
    ///  0 1 2 3
    ///  4 5 6 7
    ///  8 9 A B
    ///  C D E F
    ///
    ///  becomes
    ///
    ///  0 4 8 C
    ///  1 5 9 D
    ///  2 6 A E
    ///  3 7 B F
    fn transpose(self) -> Self {
        let GameState(raw_state) = self;
        let a1 = raw_state & 0xF0F00F0FF0F00F0Fu64;
        let a2 = raw_state & 0x0000F0F00000F0F0u64;
        let a3 = raw_state & 0x0F0F00000F0F0000u64;
        let a = a1 | (a2 << 12) | (a3 >> 12);

        let b1 = a & 0xFF00FF0000FF00FFu64;
        let b2 = a & 0x00FF00FF00000000u64;
        let b3 = a & 0x00000000FF00FF00u64;

        GameState(b1 | (b2 >> 24) | (b3 << 24))
    }

    /// Check that a move changed the game state
    fn validate_move(self, prev: GameState) -> Option<Self> {
        if self == prev { None } else { Some(self) }
    }
}

/// Stores functions and constatns reletated to bitwise operations that
/// Are not directily reltated to the GameState
mod bitwise_helpers {
    /// Mask used to take the rightmost column of a grid.
    pub const COL_MASK: u64 = 0x000F000F000F000Fu64;

    // Mask used to take the top row of a grid.
    pub const ROW_MASK: u64 = 0xFFFFu64;

    // Reverse a single row from a grid
    pub fn rev_row(row: u16) -> u16 {
        (row >> 12) | ((row >> 4) & 0x00F0) | ((row << 4) & 0x0F00) | ((row << 12) & 0xF000)
    }

    // Covert a row into the eqivlent column
    pub fn unpack_col(row: u16) -> u64 {
        let row64 = row as u64;
        return (row64 | (row64 << 12) | (row64 << 24) | (row64 << 36)) & COL_MASK;
    }
}

/// Implments move functions and init functions that interact with the cache.
impl GameEngine {
    pub fn new() -> Box<Self> {
        Box::new(GameEngine {
            row_left_table: [0; 65536],
            row_right_table: [0; 65536],
            col_up_table: [0; 65536],
            col_down_table: [0; 65536],
            score_table: [0.0; 65536],
        })
    }

    /// Initalise the cache for moves and score used by the game engine.
    pub fn init(&mut self) {
        // Loops through evey possible row
        for row in 0..65536 {
            let mut line = [
                row & 0xf,
                (row >> 4) & 0xf,
                (row >> 8) & 0xf,
                (row >> 12) & 0xf,
            ];

            self.score_table[row] = line.iter().fold(0f64, |sum, rank| {
                sum + if *rank > 2 {
                    ((*rank - 1) * (1 << rank)) as f64
                } else {
                    0f64
                }
            });

            let mut move_to = 0;
            while move_to < 3 {
                let mut move_from = 4;
                for j in (move_to + 1)..4 {
                    if line[j] != 0 {
                        move_from = j;
                        break;
                    }
                }

                if move_from == 4 {
                    break;
                }

                if line[move_to] == 0 {
                    line[move_to] = line[move_from];
                    line[move_from] = 0;
                } else {
                    if line[move_from] == line[move_to] {
                        if line[move_from] != 0xf {
                            line[move_to] += 1;
                        }
                        line[move_from] = 0;
                    }
                    move_to += 1;
                }
            }

            let result = line[0] | (line[1] << 4) | (line[2] << 8) | (line[3] << 12);

            let rev_row = bitwise_helpers::rev_row(row as u16);
            let rev_result = bitwise_helpers::rev_row(result as u16);

            self.row_left_table[row] = row as u16 ^ result as u16;
            self.row_right_table[rev_row as usize] = rev_row ^ rev_result;
            self.col_up_table[row] = unpack_col(row as u16) ^ unpack_col(result as u16);
            self.col_down_table[rev_row as usize] = unpack_col(rev_row) ^ unpack_col(rev_result);
        }
    }

    fn move_up(&self, state: GameState) -> GameState {
        let GameState(mut next_state) = state;
        let GameState(transpose) = state.transpose();
        next_state ^= self.col_up_table[(transpose & bitwise_helpers::ROW_MASK) as usize];
        next_state ^=
            self.col_up_table[((transpose >> 16) & bitwise_helpers::ROW_MASK) as usize] << 4;
        next_state ^=
            self.col_up_table[((transpose >> 32) & bitwise_helpers::ROW_MASK) as usize] << 8;
        next_state ^=
            self.col_up_table[((transpose >> 48) & bitwise_helpers::ROW_MASK) as usize] << 12;

        GameState(next_state)
    }

    fn move_down(&self, state: GameState) -> GameState {
        let GameState(mut next_state) = state;
        let GameState(transpose) = state.transpose();
        next_state ^= self.col_down_table[(transpose & bitwise_helpers::ROW_MASK) as usize];
        next_state ^=
            self.col_down_table[((transpose >> 16) & bitwise_helpers::ROW_MASK) as usize] << 4;
        next_state ^=
            self.col_down_table[((transpose >> 32) & bitwise_helpers::ROW_MASK) as usize] << 8;
        next_state ^=
            self.col_down_table[((transpose >> 48) & bitwise_helpers::ROW_MASK) as usize] << 12;

        GameState(next_state)
    }

    fn move_left(&self, state: GameState) -> GameState {
        let GameState(mut next_state) = state;
        next_state ^=
            (self.row_left_table[(next_state & bitwise_helpers::ROW_MASK) as usize]) as u64;
        next_state ^=
            (self.row_left_table[((next_state >> 16) & bitwise_helpers::ROW_MASK) as usize] as u64)
                << 16;
        next_state ^=
            (self.row_left_table[((next_state >> 32) & bitwise_helpers::ROW_MASK) as usize] as u64)
                << 32;
        next_state ^=
            (self.row_left_table[((next_state >> 48) & bitwise_helpers::ROW_MASK) as usize] as u64)
                << 48;

        GameState(next_state)
    }

    fn move_right(&self, state: GameState) -> GameState {
        let GameState(mut next_state) = state;

        next_state ^=
            (self.row_right_table[(next_state & bitwise_helpers::ROW_MASK) as usize]) as u64;
        next_state ^= (self.row_right_table
            [((next_state >> 16) & bitwise_helpers::ROW_MASK) as usize]
            as u64)
            << 16;
        next_state ^= (self.row_right_table
            [((next_state >> 32) & bitwise_helpers::ROW_MASK) as usize]
            as u64)
            << 32;
        next_state ^= (self.row_right_table
            [((next_state >> 48) & bitwise_helpers::ROW_MASK) as usize]
            as u64)
            << 48;

        GameState(next_state)
    }
}

/// Higher level level implmentation of game state that don't rellay on bitwise operations
impl GameState {
    /// Place a tile on the grid given a rank and offset
    /// Will return the new GameState
    fn insert_tile_rank(self, rank: u64, offset: u64) -> Self {
        let mut pos = 0;
        while self.get_tile_rank(pos) != 0 {
            pos += 1;
        }

        for _ in 0..offset {
            pos += 1;
            while self.get_tile_rank(pos) != 0 {
                pos += 1;
            }
        }

        self.set_tile_rank(rank, pos)
    }

    /// Insert a tile a (90% chance) 2 or (10% chacne) 4 on the gird given a random number generter
    /// It is assumed that Rng is a reasonble unweighted number generator
    fn insert_random_tile(self, rnd: &mut dyn rand::Rng) -> Self {
        let offset: u64 = (*rnd).random_range(0..self.count_emptys());
        let prob: u64 = (*rnd).random_range(0..10);
        let rank = if prob == 9 { 2u64 } else { 1u64 };
        self.insert_tile_rank(rank, offset)
    }

    /// Make a move, given a move dir and engine
    /// If the move is invalid, None will be returned
    /// If the move is valid the Some(new game state) will be returned
    /// If the direction is EngGame, the starting game state will be returned again.
    fn make_move(self, dir: Direction, engine: &Box<GameEngine>) -> Option<Self> {
        match dir {
            Direction::Up => engine.move_up(self).validate_move(self),
            Direction::Left => engine.move_left(self).validate_move(self),
            Direction::Down => engine.move_down(self).validate_move(self),
            Direction::Right => engine.move_right(self).validate_move(self),
            Direction::EndGame => Some(self),
        }
    }
}

/// A heurstic using weigted cells
/// Currently not used in the default setup
static CORNER_HEURISTIC: SymetricalBasedHueristic = SymetricalBasedHueristic([
    [-5f64, -3f64, 1f64, 3f64],
    [-3f64, 1f64, 3f64, 5f64],
    [1f64, 3f64, 5f64, 7f64],
    [3f64, 5f64, 7f64, 9f64],
]);

#[derive(Debug)]
/// Represent information critical for running a ExpectimaxAlgorithm to play game.
struct ExpectimaxRoot {
    /// engine so that moves and score information can be cached
    engine: Box<GameEngine>,

    /// Heurstic used to evalate how good game state is, when the algorithm can't run deeper
    heurisitc: Box<dyn Heuristic + Send + Sync>,
}

impl ExpectimaxRoot {
    /// Recomend the best move given a game state
    /// returns the Direction of the move
    async fn recomend_move(self: Arc<Self>, state: GameState) -> Direction {
        let start = SystemTime::now();
        let (dir, score) = self._move_node(state, 1.0).await;
        match start.elapsed() {
            Ok(elapsed) => println!(
                "Recomending Move {:?} with heurstic score of {} ({}s)\n ",
                dir,
                score,
                elapsed.as_secs_f32()
            ),
            Err(err) => print!("Time ellapsed produced err {}", err),
        }
        dir
    }

    /// This function exsits due to limitations of rust async system
    /// Recursive async methods sadly are not possible, as behind the scenes it leads to infnitly
    /// long types
    ///
    /// This function is work arround that avoids this issue
    ///
    /// Its usage is the same as _move_node, but the only the score of the best move is returned,
    /// the direction is droppped.
    /// _move_node is prefrable in all possible cases.
    fn _move_node_wrapper(
        self: Arc<Self>,
        state: GameState,
        current_prob: f64,
    ) -> Pin<Box<dyn Future<Output = f64> + Send>> {
        Box::pin(async move { self._move_node(state, current_prob).await.1 })
    }

    /// Represents a node in expectimax were a player would be making a move.
    /// This will asycrounsly proccess possible move from one of these nodes.
    ///
    /// Given a state and the probabilty of the current node it will explore possible moves, return
    /// the (Direction, score:f64) of the best move
    /// If a node has a chance of be reached < 0.01% it will not be explored.
    async fn _move_node(self: Arc<Self>, state: GameState, current_prob: f64) -> (Direction, f64) {
        let mut tasks = JoinSet::new();
        for dir in [
            Direction::Up,
            Direction::Left,
            Direction::Down,
            Direction::Right,
        ] {
            let local_self = Arc::clone(&self);
            tasks.spawn(async move {
                match state.make_move(dir, &local_self.engine) {
                    Some(next_state) => {
                        if current_prob < 0.0001f64 {
                            (dir, local_self.heurisitc.heuristic(next_state))
                        } else {
                            (dir, local_self._chance_node(next_state, current_prob).await)
                        }
                    }
                    None => (Direction::EndGame, f64::NEG_INFINITY),
                }
            });
        }
        let moves = tasks.join_all().await;
        moves.iter().fold((Direction::EndGame, 0.0), |max, i| {
            let max_v = i.1.max(max.1);
            if max.1 == max_v { max } else { *i }
        })
    }

    /// Calculate the the score of a chance node given a state and probabilty of reaching a node
    ///
    /// If the current_prob (probabilty of raching a node) is less than 0.01% a node will be
    /// evaluted will a heurstic
    /// otherwise possible moves from that node will be explored.
    ///
    /// This function does not directly spawn new async tasks to avoid creating more than necessary
    /// however functions called by it often will
    ///
    /// The return is simply a float represtning how good the state is
    async fn _chance_node(self: Arc<Self>, state: GameState, current_prob: f64) -> f64 {
        let empty_count = state.count_emptys();
        let mut sum = 0f64;

        for i in 0..(empty_count * 2) {
            let rank = i % 2;
            let offset = i / 2;
            let weight = [0.9f64, 0.1f64][rank as usize];
            let next = state.insert_tile_rank(rank + 1, offset);
            sum += weight
                * if current_prob < 0.0001f64 {
                    self.heurisitc.heuristic(next)
                } else {
                    Arc::clone(&self)
                        ._move_node_wrapper(
                            next,
                            current_prob * (weight / (empty_count * 2) as f64),
                        )
                        .await
                }
        }
        sum / empty_count as f64
    }
}

#[derive(Debug)]
/// A simple heurstic about weighting how valuable having a high number in a specfic cell is.
/// The heurstic is symetric as it is consdiers
///  1. As is
///  2. Mirroed horzontially
///  3. Mirroed verticaly
///  4. Mirroed in both axis
/// The highset score is returned.
struct SymetricalBasedHueristic([[f64; 4]; 4]);

#[derive(Debug)]
/// A more advanced heurstic that looks at the relationship between tiles rather than
/// just wre they are in the grid
struct MonotonyHeurstic {
    loss_penalty: f64,
    monotonicity_power: f64,
    monotonicity_weight: f64,
    sum_power: f64,
    sum_weight: f64,
    merges_weight: f64,
    empty_weight: f64,
    score_table: [f64; 65536],
    score_table_edge: [f64; 65536],
}

/// Define generic heurstic type allowing them to easily be swapped out.
trait Heuristic: fmt::Debug {
    /// Evaluate a te result of a heurstic given a game state.
    /// return type is f64 higher values are better, lower values a worse.
    /// Diffrent Implmentations may have diffrent scales.
    fn heuristic(&self, state: GameState) -> f64;
}

impl Heuristic for SymetricalBasedHueristic {
    fn heuristic(&self, state: GameState) -> f64 {
        let mut sums = (0f64, 0f64, 0f64, 0f64);
        for row in 0..4 {
            for col in 0..4 {
                let pos = Pos(row, col);

                sums.0 += self.0[row as usize][col as usize]
                    .powi(state.get_tile_rank(pos.to_index()) as i32);
                sums.1 += self.0[3 - row as usize][col as usize]
                    .powi(state.get_tile_rank(pos.to_index()) as i32);
                sums.2 += self.0[row as usize][3 - col as usize]
                    .powi(state.get_tile_rank(pos.to_index()) as i32);
                sums.3 += self.0[3 - row as usize][3 - col as usize]
                    .powi(state.get_tile_rank(pos.to_index()) as i32)
            }
        }
        sums.0.max(sums.1.max(sums.2.max(sums.3)))
    }
}

impl Heuristic for MonotonyHeurstic {
    fn heuristic(&self, state: GameState) -> f64 {
        let t_state = state.transpose();
        let mut score = 0f64;
        let mut t_score = 0f64;

        for row in 0..4 {
            score += self.full_heuristic_row(state, row);
            t_score += self.full_heuristic_row(t_state, row);
        }
        score + t_score
    }
}

impl MonotonyHeurstic {
    fn init_table(&mut self) {
        for row in 0..65536 {
            // Create a game state with 'row' as first row.
            let game_state = GameState(row);
            self.score_table[row as usize] = self.calc_full_heuristic_row(game_state, false);
            self.score_table_edge[row as usize] = self.calc_full_heuristic_row(game_state, true);
        }
    }
    fn calc_full_heuristic_row(&self, state: GameState, sum: bool) -> f64 {
        return self.main_heuristic_row(state, 0, sum) - self.monotonicity_row(state, 0);
    }

    fn full_heuristic_row(&self, state: GameState, row: i32) -> f64 {
        let row_bits = state.get_row_bits(row);
        self.score_table_edge[row_bits as usize]
    }

    fn main_heuristic_row(&self, state: GameState, row: i32, count_sum: bool) -> f64 {
        let mut sum = 0f64;
        let mut empty = 0;
        let mut merges = 0;

        let mut prev = 0;
        let mut counter = 0;

        for col in 0..4 {
            let pos = Pos(row, col);
            let rank = state.get_tile_rank(pos.to_index());
            if count_sum {
                sum += (rank as f64).powf(self.sum_power)
            };
            if rank == 0 {
                empty += 1;
            } else {
                if prev == rank {
                    counter += 1;
                } else if counter > 0 {
                    merges += 1 + counter;
                    counter = 0;
                }
                prev = rank;
            }
        }
        if counter > 0 {
            merges += 1 + counter;
        }
        self.loss_penalty
            + self.empty_weight * empty as f64
            + self.merges_weight * merges as f64
            + self.sum_weight * sum as f64
    }

    fn monotonicity_row(&self, state: GameState, row: i32) -> f64 {
        let mut monotonicity_left = 0f64;
        let mut monotonicity_right = 0f64;

        for col in 1..4 {
            let rank = state.get_tile_rank(Pos(row, col).to_index());
            let prev_rank = state.get_tile_rank(Pos(row, col - 1).to_index());
            if prev_rank > rank {
                monotonicity_left += (prev_rank as f64).powf(self.monotonicity_power)
                    - (rank as f64).powf(self.monotonicity_power);
            } else {
                monotonicity_right += (rank as f64).powf(self.monotonicity_power)
                    - (prev_rank as f64).powf(self.monotonicity_power);
            }
        }
        self.monotonicity_weight * monotonicity_left.min(monotonicity_right)
    }
}

/// Display a GameState in a presentable format
///
/// Caution: this will always take mutiple lines.
impl Display for GameState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for i in 0..4 {
            for j in 0..4 {
                write!(f, " {} ", self.get_tile_string(i * 4 + j))?;
            }
            write!(f, "\n")?;
        }
        let GameState(raw_state) = self;
        write!(f, "Raw: 0x{:x}", raw_state)
    }
}

#[tokio::main]
async fn main() {
    println!("Building Heuristic...");
    let mut mono_heurstic = Box::new(MonotonyHeurstic {
        loss_penalty: 200000f64,
        monotonicity_power: 4f64,
        monotonicity_weight: 47f64,
        sum_power: 4f64,
        sum_weight: 11f64,
        merges_weight: 700f64,
        empty_weight: 270f64,
        score_table: [0f64; 65536],
        score_table_edge: [0f64; 65536],
    });
    mono_heurstic.init_table();

    println!("Building Engine...");
    let mut engine = GameEngine::new();
    engine.init();

    let mut rnd = rand::rng();

    // Create a game with 2 random tiles
    let mut state = GameState(0)
        .insert_random_tile(&mut rnd)
        .insert_random_tile(&mut rnd);

    let solver = Arc::new(ExpectimaxRoot {
        engine: engine,
        heurisitc: mono_heurstic,
    });
    println!("Starting State:\n{}", state);
    // Exit conditon: move EndGame is recomend by expectimax algorithm
    // This move is only recomened when no over moves are valid.
    loop {
        let dir = Arc::clone(&solver).recomend_move(state).await;

        if dir == Direction::EndGame {
            println!("Game Over!");
            break;
        }

        println!("{:?}", dir);
        state = state
            .make_move(dir, &solver.engine)
            .expect("Recommned Move was invalid")
            .insert_random_tile(&mut rnd);

        println!("Post Move State:\n{}", state);
    }
    println!("End State:\n{}", state);
}
