//! Engine-backed decisions for the Playground game arena.
//!
//! The browser is only a renderer: every game action is requested from this module
//! through `POST /api/v1/games/:game/step`. Decisions use the real Rust environments
//! from `alr-games` (Dino, Pong state, Blackjack, Bomberman, FPS, Worms) and the
//! deterministic Hamiltonian policy for Snake, plus a Dellacherie placement search
//! for Tetris. No LLM is called per action.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::time::Instant;

use alr_games::{
    Bomb, BombermanEnemy, BombermanEnvironment, BombermanPlayer, Card, CardAction,
    CardGameEnvironment, CardRank, CardSuit, CellType, ChromeDinoEnvironment, DinoObservation,
    FpsGameEnvironment, GamePhase, ObstacleType, PlayerState3D, Target3D,
};
use alr_world::Vec3;

/// Request body for one engine decision.
#[derive(Debug, Deserialize)]
pub struct GameStepRequest {
    /// Deterministic seed used when a Rust environment needs constructing.
    #[serde(default)]
    pub seed: u64,
    /// Full observation produced by the renderer for the current tick.
    pub observation: Value,
}

/// `POST /api/v1/games/:game/step` — the ALR decides the next action.
pub async fn handle_game_step(
    Path(game): Path<String>,
    Json(request): Json<GameStepRequest>,
) -> Response {
    let started = Instant::now();
    match decide(&game, &request.observation, request.seed) {
        Ok((action, engine, payload)) => Json(json!({
            "game": game,
            "action": action,
            "engine": engine,
            "latency_micros": started.elapsed().as_micros() as u64,
            "payload": payload,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "game": game, "error": error })),
        )
            .into_response(),
    }
}

type Decision = Result<(String, &'static str, Value), String>;

/// Routes one observation to the engine policy for the requested game.
pub fn decide(game: &str, observation: &Value, seed: u64) -> Decision {
    match game {
        "snake" => decide_snake(observation),
        "dino" => decide_dino(observation, seed),
        "pong" => decide_pong(observation),
        "cards" => decide_cards(observation, seed),
        "bomberman" => decide_bomberman(observation, seed),
        "fps" => decide_fps(observation, seed),
        "worms" => decide_worms(observation, seed),
        "tetris" => decide_tetris(observation),
        other => Err(format!("unknown game: {other}")),
    }
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn number(value: &Value, key: &str) -> Result<f32, String> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .ok_or_else(|| format!("missing numeric field `{key}`"))
}

fn integer(value: &Value, key: &str) -> Result<i32, String> {
    value
        .get(key)
        .and_then(Value::as_i64)
        .map(|v| v as i32)
        .ok_or_else(|| format!("missing integer field `{key}`"))
}

fn boolean(value: &Value, key: &str) -> Result<bool, String> {
    value
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("missing boolean field `{key}`"))
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing array field `{key}`"))
}

// ---------------------------------------------------------------------------
// Snake — deterministic Hamiltonian cycle with safe shortcuts.
// ---------------------------------------------------------------------------

const SNAKE_COLS: i32 = 28;
const SNAKE_ROWS: i32 = 21;

fn build_snake_cycle(width: i32, height: i32) -> Vec<(i32, i32)> {
    if width % 2 != 0 {
        return build_snake_cycle(height, width)
            .into_iter()
            .map(|(x, y)| (y, x))
            .collect();
    }
    let mut cycle = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        cycle.push((0, y));
    }
    for x in 1..width {
        cycle.push((x, height - 1));
    }
    for x in (1..width).rev() {
        let k = width - 1 - x;
        if k % 2 == 0 {
            for y in (0..height - 1).rev() {
                cycle.push((x, y));
            }
        } else {
            for y in 0..height - 1 {
                cycle.push((x, y));
            }
        }
    }
    cycle
}

fn snake_body(observation: &Value) -> Result<Vec<(i32, i32)>, String> {
    let mut body = Vec::new();
    for segment in array(observation, "body")? {
        body.push((integer(segment, "x")?, integer(segment, "y")?));
    }
    Ok(body)
}

fn decide_snake(observation: &Value) -> Decision {
    let width = observation
        .get("width")
        .and_then(Value::as_i64)
        .map(|v| v as i32)
        .unwrap_or(SNAKE_COLS);
    let height = observation
        .get("height")
        .and_then(Value::as_i64)
        .map(|v| v as i32)
        .unwrap_or(SNAKE_ROWS);
    if !(2..=128).contains(&width) || !(2..=128).contains(&height) || (width * height) % 2 != 0 {
        return Err("snake board must have an even number of cells".to_string());
    }

    let head_value = observation
        .get("head")
        .ok_or_else(|| "missing `head`".to_string())?;
    let head = (integer(head_value, "x")?, integer(head_value, "y")?);
    let direction_value = observation
        .get("direction")
        .ok_or_else(|| "missing `direction`".to_string())?;
    let direction = (
        integer(direction_value, "x")?,
        integer(direction_value, "y")?,
    );
    let food = match observation.get("food") {
        Some(value) if !value.is_null() => (integer(value, "x")?, integer(value, "y")?),
        _ => return Err("missing `food`".to_string()),
    };
    let body = snake_body(observation)?;
    if body.is_empty() {
        return Err("empty snake body".to_string());
    }
    let tail = *body.last().unwrap();
    let inside = |(x, y): (i32, i32)| (0..width).contains(&x) && (0..height).contains(&y);
    let occupied: HashSet<_> = body.iter().copied().collect();
    if body[0] != head
        || occupied.len() != body.len()
        || !body.iter().copied().all(inside)
        || body
            .windows(2)
            .any(|pair| pair[0].0.abs_diff(pair[1].0) + pair[0].1.abs_diff(pair[1].1) != 1)
        || !inside(food)
        || occupied.contains(&food)
        || !matches!(direction, (0, -1) | (0, 1) | (-1, 0) | (1, 0))
    {
        return Err("invalid snake observation".to_string());
    }

    let cycle = build_snake_cycle(width, height);
    let total = cycle.len();
    let index_by_cell: std::collections::HashMap<(i32, i32), usize> =
        cycle.iter().enumerate().map(|(i, c)| (*c, i)).collect();
    let index_map = |cell: (i32, i32)| -> Option<usize> {
        if cell.0 < 0 || cell.0 >= width || cell.1 < 0 || cell.1 >= height {
            return None;
        }
        index_by_cell.get(&cell).copied()
    };
    let body_without_tail: std::collections::HashSet<(i32, i32)> = body
        .iter()
        .take(body.len().saturating_sub(1))
        .copied()
        .collect();

    let free_cell = |cell: (i32, i32)| -> bool {
        cell.0 >= 0
            && cell.0 < width
            && cell.1 >= 0
            && cell.1 < height
            && !body_without_tail.contains(&cell)
            && (cell.0 - head.0, cell.1 - head.1) != (-direction.0, -direction.1)
    };
    let dirs = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    let mut chosen: Option<(i32, i32)> = None;

    if let (Some(h), Some(t)) = (index_map(head), index_map(tail)) {
        let forward = |idx: usize| (idx + total - h) % total;
        let arc = if body.len() == 1 {
            total
        } else {
            (t + total - h) % total
        };
        // A normal autonomous run preserves cyclic tail-to-head ordering.
        // Never jump beyond the tail or skip food ahead of the head.
        let ordered = body
            .windows(2)
            .map(|pair| (index_by_cell[&pair[0]] + total - index_by_cell[&pair[1]]) % total)
            .sum::<usize>()
            < total;
        if ordered {
            let food_distance = forward(index_by_cell[&food]);
            chosen = dirs
                .iter()
                .map(|d| (head.0 + d.0, head.1 + d.1))
                .filter(|&next| free_cell(next))
                .filter_map(|next| {
                    let distance = forward(index_map(next)?);
                    (distance > 0 && distance <= arc && distance <= food_distance)
                        .then_some((distance, next))
                })
                .max_by_key(|(distance, _)| *distance)
                .map(|(_, next)| next);
        }
    }

    if chosen.is_none() {
        // Safety net for arbitrary states: maximize reachable space without reversing.
        let head_reach = |cell: (i32, i32)| -> usize {
            let mut seen = std::collections::HashSet::new();
            let mut queue = std::collections::VecDeque::new();
            seen.insert(cell);
            queue.push_back(cell);
            while let Some(curr) = queue.pop_front() {
                for d in dirs {
                    let next = (curr.0 + d.0, curr.1 + d.1);
                    if next.0 < 0 || next.0 >= width || next.1 < 0 || next.1 >= height {
                        continue;
                    }
                    if seen.contains(&next) || body_without_tail.contains(&next) {
                        continue;
                    }
                    seen.insert(next);
                    queue.push_back(next);
                }
            }
            seen.len()
        };
        let mut best_space = 0usize;
        for d in dirs {
            if d.0 == -direction.0 && d.1 == -direction.1 {
                continue;
            }
            let next = (head.0 + d.0, head.1 + d.1);
            if !free_cell(next) {
                continue;
            }
            let space = head_reach(next);
            if space >= best_space {
                best_space = space;
                chosen = Some(next);
            }
        }
    }

    let Some(next) = chosen else {
        return Ok((
            "GAME_OVER".to_string(),
            "alr-engine/snake.hamiltonian",
            json!({"reason":"no_legal_move"}),
        ));
    };
    if !free_cell(next) {
        return Err("engine produced an illegal snake move".to_string());
    }

    let name = match (next.0 - head.0, next.1 - head.1) {
        (0, -1) => "UP",
        (0, 1) => "DOWN",
        (-1, 0) => "LEFT",
        (1, 0) => "RIGHT",
        _ => return Err("snake move is not adjacent".to_string()),
    };
    Ok((
        name.to_string(),
        "alr-engine/snake.hamiltonian",
        json!({ "next": { "x": next.0, "y": next.1 } }),
    ))
}

// ---------------------------------------------------------------------------
// Dino — alr-games `safe_actions_for` policy.
// ---------------------------------------------------------------------------

fn obstacle_type(name: &str) -> ObstacleType {
    match name {
        "LargeCactus" => ObstacleType::LargeCactus,
        "TripleCactus" => ObstacleType::TripleCactus,
        "PterodactylLow" => ObstacleType::PterodactylLow,
        "PterodactylMid" => ObstacleType::PterodactylMid,
        "PterodactylHigh" => ObstacleType::PterodactylHigh,
        _ => ObstacleType::SmallCactus,
    }
}

fn decide_dino(observation: &Value, seed: u64) -> Decision {
    let speed = number(observation, "speed")?;
    let dino_y = number(observation, "dino_y")?;
    let dino_velocity_y = number(observation, "dino_velocity_y").unwrap_or(0.0);
    let is_ducking = boolean(observation, "is_ducking").unwrap_or(false);
    let is_jumping = boolean(observation, "is_jumping").unwrap_or(false);

    let nearest = observation.get("nearest").filter(|v| !v.is_null());
    let obs = match nearest {
        Some(value) => DinoObservation {
            distance_to_obstacle: number(value, "distance")?,
            obstacle_width: number(value, "width").unwrap_or(0.0),
            obstacle_height: number(value, "height").unwrap_or(0.0),
            obstacle_y: number(value, "y").unwrap_or(0.0),
            obstacle_speed: number(value, "speed").unwrap_or(speed),
            dino_y,
            dino_velocity_y,
            is_ducking,
            is_jumping,
            nearest_obstacle_type: value.get("type").and_then(Value::as_str).map(obstacle_type),
        },
        None => DinoObservation {
            distance_to_obstacle: 9999.0,
            obstacle_width: 0.0,
            obstacle_height: 0.0,
            obstacle_y: 0.0,
            obstacle_speed: speed,
            dino_y,
            dino_velocity_y,
            is_ducking,
            is_jumping,
            nearest_obstacle_type: None,
        },
    };

    let mut env = ChromeDinoEnvironment::new(seed);
    env.speed = speed;
    env.dino_y = dino_y;
    env.is_jumping = is_jumping;
    let (_, action) = env.safe_actions_for(&obs);
    Ok((
        action,
        "alr-games/dino.safe_actions_for",
        json!({ "distance": obs.distance_to_obstacle }),
    ))
}

// ---------------------------------------------------------------------------
// Pong — deterministic interception policy over the engine's Pong state.
// ---------------------------------------------------------------------------

fn decide_pong(observation: &Value) -> Decision {
    let ball_y = number(observation, "ball_y")?;
    let ball_x = number(observation, "ball_x")?;
    let ball_vx = number(observation, "ball_vx")?;
    let ball_vy = number(observation, "ball_vy").unwrap_or(0.0);
    let paddle_y = number(observation, "paddle_y")?;
    let paddle_height = number(observation, "paddle_height").unwrap_or(60.0);
    let height = number(observation, "height").unwrap_or(420.0);
    let width = number(observation, "width").unwrap_or(560.0);
    let paddle_speed = number(observation, "paddle_speed").unwrap_or(9.0);
    let right_paddle_y = number(observation, "right_paddle_y").unwrap_or(180.0);
    if ![
        ball_x,
        ball_y,
        ball_vx,
        ball_vy,
        paddle_y,
        right_paddle_y,
        height,
        width,
        paddle_height,
        paddle_speed,
    ]
    .iter()
    .all(|v| v.is_finite())
        || height <= 24.0
        || width <= 72.0
        || paddle_height <= 0.0
        || paddle_height > height
        || paddle_speed <= 0.0
    {
        return Err("invalid Pong geometry".to_string());
    }

    // Match the renderer's discrete crossing tick and reflected wall trajectory.
    let predict = |plane: f32, toward: bool| {
        if !toward || ball_vx.abs() < 0.001 {
            return height / 2.0;
        }
        let ticks = ((plane - ball_x) / ball_vx).ceil().max(1.0);
        let span = height - 24.0;
        let phase = (ball_y + ball_vy * ticks - 12.0).rem_euclid(2.0 * span);
        12.0 + phase.min(2.0 * span - phase)
    };
    let left_target = predict(36.0, ball_vx < 0.0);
    let right_target = predict(width - 36.0, ball_vx > 0.0);
    let intercept = |paddle_top: f32, target: f32| -> &'static str {
        let center = paddle_top + paddle_height / 2.0;
        let delta = target - center;
        if delta > paddle_speed {
            "DOWN"
        } else if delta < -paddle_speed {
            "UP"
        } else {
            "STAY"
        }
    };

    let action = intercept(paddle_y, left_target);
    let right_action = intercept(right_paddle_y, right_target);
    Ok((
        action.to_string(),
        "alr-engine/pong.intercept",
        json!({ "ball_x": ball_x, "right_action": right_action, "left_intercept_y": left_target, "right_intercept_y": right_target }),
    ))
}

// ---------------------------------------------------------------------------
// Blackjack — alr-games `CardGameEnvironment::recommend_action`.
// ---------------------------------------------------------------------------

fn card_from_value(value: u8) -> Card {
    let rank = match value {
        2 => CardRank::Two,
        3 => CardRank::Three,
        4 => CardRank::Four,
        5 => CardRank::Five,
        6 => CardRank::Six,
        7 => CardRank::Seven,
        8 => CardRank::Eight,
        9 => CardRank::Nine,
        11 => CardRank::Ace,
        _ => CardRank::Ten,
    };
    Card::new(rank, CardSuit::Spades)
}

fn decide_cards(observation: &Value, seed: u64) -> Decision {
    let player_cards: Vec<Card> = array(observation, "player_cards")?
        .iter()
        .filter_map(Value::as_u64)
        .map(|v| card_from_value(v as u8))
        .collect();
    let dealer_cards: Vec<Card> = array(observation, "dealer_cards")?
        .iter()
        .filter_map(Value::as_u64)
        .map(|v| card_from_value(v as u8))
        .collect();

    let mut env = CardGameEnvironment::new(seed);
    env.dealer_hand.cards = dealer_cards;
    env.phase = GamePhase::PlayerTurn;
    // The engine's policy ignores the dealer hole card; the deck is the shoe minus
    // the cards already visible in the player's hand.
    env.deck = (2..=9)
        .flat_map(|value| (0..4).map(move |_| card_from_value(value)))
        .chain((0..4).map(|_| card_from_value(10)))
        .chain((0..4).map(|_| card_from_value(11)))
        .collect();
    for card in &player_cards {
        if let Some(index) = env
            .deck
            .iter()
            .position(|candidate| candidate.blackjack_value() == card.blackjack_value())
        {
            env.deck.remove(index);
        }
    }
    env.player_hand.cards = player_cards;
    let bust = env.bust_probability();
    let action = match env.recommend_action() {
        CardAction::Stand => "STAND",
        CardAction::Hit => "HIT",
        CardAction::Double => "HIT",
    };
    Ok((
        action.to_string(),
        "alr-games/cards.recommend_action",
        json!({ "bust_probability": bust, "score": env.player_hand.score() }),
    ))
}

// ---------------------------------------------------------------------------
// Bomberman — alr-games `recommend_action` over the browser arena state.
// ---------------------------------------------------------------------------

fn cell_from_code(code: i64) -> CellType {
    match code {
        2 => CellType::HardBlock,
        1 => CellType::SoftBlock,
        _ => CellType::Empty,
    }
}

type BombermanCell = (usize, usize);

const PLAYGROUND_BOMB_TIMER: usize = 14;
const BM_MOVES: [(isize, isize, &str); 4] = [
    (0, -1, "MOVE_UP"),
    (0, 1, "MOVE_DOWN"),
    (-1, 0, "MOVE_LEFT"),
    (1, 0, "MOVE_RIGHT"),
];

fn bm_neighbors(cell: BombermanCell) -> impl Iterator<Item = (BombermanCell, &'static str)> {
    BM_MOVES.into_iter().filter_map(move |(dx, dy, action)| {
        Some((
            (
                cell.0.checked_add_signed(dx)?,
                cell.1.checked_add_signed(dy)?,
            ),
            action,
        ))
    })
}

fn bm_in_blast(cell: BombermanCell, origin: BombermanCell) -> bool {
    cell.0.abs_diff(origin.0) + cell.1.abs_diff(origin.1) <= 1
}

// The renderer moves enemies horizontally. Exclude their occupied cells and
// both possible adjacent destinations. This is a conservative one-tick hazard
// set, not a guarantee about all future random enemy movement.
fn bm_enemy_hazards(env: &BombermanEnvironment) -> HashSet<BombermanCell> {
    let mut danger = HashSet::new();
    for enemy in env.enemies.iter().filter(|enemy| enemy.alive) {
        danger.insert((enemy.x, enemy.y));
        for x in [enemy.x.checked_sub(1), enemy.x.checked_add(1)]
            .into_iter()
            .flatten()
        {
            if env.is_walkable(x, enemy.y) {
                danger.insert((x, enemy.y));
            }
        }
    }
    danger
}

/// Find a walkable escape outside a radius-one blast before its detonation.
/// A newly placed bomb consumes the current tick, leaving thirteen moves.
fn bm_escape(
    env: &BombermanEnvironment,
    start: BombermanCell,
    origin: BombermanCell,
    moves_left: usize,
    enemy_hazards: &HashSet<BombermanCell>,
) -> Option<(&'static str, usize)> {
    let mut queue = VecDeque::from([(start, "STAY", 0usize)]);
    let mut visited = HashSet::from([start]);
    while let Some((cell, first, depth)) = queue.pop_front() {
        if !bm_in_blast(cell, origin) && !enemy_hazards.contains(&cell) {
            return Some((first, depth));
        }
        if depth >= moves_left {
            continue;
        }
        for (next, action) in bm_neighbors(cell) {
            if next == origin
                || !env.is_walkable(next.0, next.1)
                || enemy_hazards.contains(&next)
                || !visited.insert(next)
            {
                continue;
            }
            queue.push_back((next, if depth == 0 { action } else { first }, depth + 1));
        }
    }
    None
}

fn bm_useful_bomb_site(env: &BombermanEnvironment, cell: BombermanCell) -> bool {
    bm_neighbors(cell).any(|((x, y), _)| {
        env.grid.get(y).and_then(|row| row.get(x)) == Some(&CellType::SoftBlock)
            || env
                .enemies
                .iter()
                .any(|enemy| enemy.alive && enemy.x == x && enemy.y == y)
    })
}

fn bm_plan(env: &BombermanEnvironment) -> (&'static str, bool, &'static str) {
    let start = (env.player.x, env.player.y);
    if !env.player.alive {
        return ("STAY", false, "terminal");
    }
    let hazards = bm_enemy_hazards(env);
    if let Some(bomb) = env.bombs.first() {
        return match bm_escape(
            env,
            start,
            (bomb.x, bomb.y),
            usize::from(bomb.timer),
            &hazards,
        ) {
            Some((action, _)) => (action, true, "escape_or_wait"),
            None => ("STAY", false, "no_verified_escape"),
        };
    }
    // Search actual reachable bomb sites, not the first open neighboring tile.
    let mut queue = VecDeque::from([(start, "STAY")]);
    let mut visited = HashSet::from([start]);
    while let Some((cell, first)) = queue.pop_front() {
        if !hazards.contains(&cell)
            && bm_useful_bomb_site(env, cell)
            && bm_escape(env, cell, cell, PLAYGROUND_BOMB_TIMER - 1, &hazards).is_some()
        {
            return if cell == start {
                if env.player.bombs_available > 0 {
                    ("PLACE_BOMB", true, "verified_bomb_site")
                } else {
                    ("STAY", true, "cooldown")
                }
            } else {
                (first, false, "approach_bomb_site")
            };
        }
        for (next, action) in bm_neighbors(cell) {
            if env.is_walkable(next.0, next.1) && !hazards.contains(&next) && visited.insert(next) {
                queue.push_back((next, if cell == start { action } else { first }));
            }
        }
    }
    // An enemy can enter the current tile before a useful bomb site is found.
    if hazards.contains(&start) {
        if let Some((_, action)) = bm_neighbors(start)
            .find(|(cell, _)| env.is_walkable(cell.0, cell.1) && !hazards.contains(cell))
        {
            return (action, false, "avoid_enemy");
        }
    }
    ("STAY", false, "no_safe_bomb_site")
}

fn decide_bomberman(observation: &Value, seed: u64) -> Decision {
    let rows: Vec<Vec<CellType>> = array(observation, "grid")?
        .iter()
        .map(|row| {
            row.as_array()
                .map(|cells| {
                    cells
                        .iter()
                        .map(|c| cell_from_code(c.as_i64().unwrap_or(0)))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    if rows.is_empty() {
        return Err("bomberman observation has an empty grid".to_string());
    }
    let height = rows.len();
    let width = rows[0].len();
    if width == 0 || width > 32 || height > 32 || rows.iter().any(|row| row.len() != width) {
        return Err("invalid Bomberman grid dimensions".to_string());
    }

    let player_value = observation
        .get("player")
        .ok_or_else(|| "missing `player`".to_string())?;
    let player = BombermanPlayer {
        x: integer(player_value, "x")? as usize,
        y: integer(player_value, "y")? as usize,
        alive: boolean(player_value, "alive").unwrap_or(true),
        bombs_available: integer(player_value, "bombs_available").unwrap_or(1) as u8,
        max_bombs: integer(player_value, "max_bombs").unwrap_or(1) as u8,
        blast_radius: integer(player_value, "blast_radius").unwrap_or(1) as u8,
        score: integer(player_value, "score").unwrap_or(0) as u32,
    };

    let mut enemies = Vec::new();
    if let Some(list) = observation.get("enemies").and_then(Value::as_array) {
        for (i, enemy) in list.iter().enumerate() {
            enemies.push(BombermanEnemy {
                id: integer(enemy, "id").unwrap_or(i as i32) as usize,
                x: integer(enemy, "x")? as usize,
                y: integer(enemy, "y")? as usize,
                alive: boolean(enemy, "alive").unwrap_or(true),
            });
        }
    }

    let mut bombs = Vec::new();
    if let Some(list) = observation.get("bombs").and_then(Value::as_array) {
        for bomb in list {
            bombs.push(Bomb {
                x: integer(bomb, "x")? as usize,
                y: integer(bomb, "y")? as usize,
                timer: integer(bomb, "timer").unwrap_or(3) as u8,
                blast_radius: integer(bomb, "blast_radius").unwrap_or(1) as u8,
                owner_id: integer(bomb, "owner_id").unwrap_or(0) as usize,
            });
        }
    }

    if player.x >= width
        || player.y >= height
        || rows[player.y][player.x] != CellType::Empty
        || enemies.iter().any(|e| e.x >= width || e.y >= height)
        || player.blast_radius != 1
        || bombs.len() > 1
        || bombs.iter().any(|b| {
            b.x >= width
                || b.y >= height
                || b.blast_radius != 1
                || b.timer == 0
                || usize::from(b.timer) > PLAYGROUND_BOMB_TIMER
        })
    {
        return Err("invalid Playground Bomberman state".to_string());
    }
    let mut env = BombermanEnvironment::new(seed);
    env.width = width;
    env.height = height;
    env.grid = rows;
    env.player = player;
    env.enemies = enemies;
    env.bombs = bombs;
    env.flames.clear();
    env.terminal = false;
    let (action, escape_verified, reason) = bm_plan(&env);
    Ok((
        action.to_string(),
        "alr-engine/bomberman.deadline_escape",
        json!({ "bombs_available": env.player.bombs_available, "escape_verified": escape_verified, "reason": reason }),
    ))
}

// ---------------------------------------------------------------------------
// FPS — alr-games target selection in FOV.
// ---------------------------------------------------------------------------

fn decide_fps(observation: &Value, seed: u64) -> Decision {
    let player_value = observation
        .get("player")
        .ok_or_else(|| "missing `player`".to_string())?;
    let position_value = player_value
        .get("position")
        .ok_or_else(|| "missing player position".to_string())?;
    let player_position = Vec3::new(
        number(position_value, "x")?,
        number(position_value, "y")?,
        number(position_value, "z")?,
    );

    let mut targets = Vec::new();
    for target in array(observation, "targets")? {
        let pos = target
            .get("position")
            .ok_or_else(|| "missing target position".to_string())?;
        targets.push(Target3D {
            id: integer(target, "id")? as usize,
            position: Vec3::new(number(pos, "x")?, number(pos, "y")?, number(pos, "z")?),
            radius: number(target, "radius").unwrap_or(0.8),
            hp: number(target, "hp").unwrap_or(100.0),
            max_hp: number(target, "max_hp").unwrap_or(100.0),
            alive: boolean(target, "alive").unwrap_or(true),
            speed: number(target, "speed").unwrap_or(0.1),
            direction: Vec3::new(1.0, 0.0, 0.0),
        });
    }

    let mut env = FpsGameEnvironment::new(seed);
    env.screen_width = number(observation, "screen_width").unwrap_or(560.0);
    env.screen_height = number(observation, "screen_height").unwrap_or(420.0);
    env.fov_degrees = number(observation, "fov").unwrap_or(65.0);
    env.player = PlayerState3D {
        position: player_position,
        pitch: number(player_value, "pitch").unwrap_or(0.0),
        yaw: number(player_value, "yaw").unwrap_or(0.0),
        crosshair_x: number(player_value, "crosshair_x").unwrap_or(env.screen_width / 2.0),
        crosshair_y: number(player_value, "crosshair_y").unwrap_or(env.screen_height / 2.0),
        ammo: integer(player_value, "ammo").unwrap_or(30) as u32,
        max_ammo: integer(player_value, "max_ammo").unwrap_or(30) as u32,
        hp: number(player_value, "hp").unwrap_or(100.0),
        recoil_pitch: 0.0,
        recoil_yaw: 0.0,
        score: integer(player_value, "score").unwrap_or(0) as u32,
    };
    env.targets = targets;
    env.terminal = false;

    if env.player.ammo == 0 {
        return Ok(("STAY".to_string(), "alr-games/fps.target_in_fov", json!({})));
    }
    match env.find_closest_target_in_fov() {
        Some((id, screen_x, screen_y)) => {
            let target = env
                .targets
                .iter()
                .find(|t| t.id == id)
                .ok_or_else(|| "missing selected FPS target".to_string())?;
            let dx = target.position.x - env.player.position.x;
            let dy = target.position.y - env.player.position.y;
            let dz = target.position.z - env.player.position.z;
            let pitch = dy.atan2(dx.hypot(dz));
            let yaw = dx.atan2(dz);
            // A shot must intersect the target sphere, not merely fall within
            // a fixed pixel tolerance independent of distance and radius.
            let offset = Vec3::new(dx, dy, dz);
            let along = offset.dot(&env.forward_vector());
            let perpendicular_sq = (offset.dot(&offset) - along * along).max(0.0);
            let under_crosshair = along > 0.0 && perpendicular_sq <= target.radius * target.radius;
            let (action, payload) = if under_crosshair {
                ("SHOOT", json!({ "target_id": id }))
            } else {
                (
                    "AIM",
                    json!({ "target_id": id, "x": screen_x, "y": screen_y, "yaw": yaw, "pitch": pitch }),
                )
            };
            Ok((action.to_string(), "alr-games/fps.target_in_fov", payload))
        }
        None => Ok(("STAY".to_string(), "alr-games/fps.target_in_fov", json!({}))),
    }
}

// ---------------------------------------------------------------------------
// Worms — trajectory search in the Playground's pixel coordinate system.
// ---------------------------------------------------------------------------

fn playground_worms_impact(
    terrain: &[f64],
    start_x: f64,
    wind: f64,
    angle: f64,
    power: f64,
) -> Option<usize> {
    let radians = angle.to_radians();
    let mut x = start_x;
    let mut y = terrain[start_x.floor() as usize] - 18.0;
    let mut vx = radians.cos() * power * 0.22;
    let mut vy = -radians.sin() * power * 0.22;
    for _ in 0..256 {
        x += vx;
        y += vy;
        vy += 0.35;
        vx += wind * 0.015;
        if x < -20.0 || x > terrain.len() as f64 + 20.0 || y > 450.0 {
            return None;
        }
        if x >= 0.0 && x < terrain.len() as f64 {
            let column = x.floor() as usize;
            if y >= terrain[column] {
                return Some(column);
            }
        }
    }
    None
}

fn decide_worms(observation: &Value, _seed: u64) -> Decision {
    let terrain: Vec<f64> = array(observation, "terrain")?
        .iter()
        .map(|v| {
            v.as_f64()
                .filter(|n| n.is_finite())
                .ok_or("invalid Worms terrain height")
        })
        .collect::<Result<_, _>>()?;
    if terrain.len() != 560 {
        return Err("Worms requires a 560-column Playground terrain".to_string());
    }
    let worms = array(observation, "worms")?;
    let active = integer(observation, "active_worm_idx").unwrap_or(0);
    if worms.len() != 2 || !(0..=1).contains(&active) {
        return Err("Worms requires two worms and a valid active index".to_string());
    }
    let shooter = number(&worms[active as usize], "x")? as f64;
    let target = number(&worms[1 - active as usize], "x")? as f64;
    let wind = observation
        .get("wind")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if ![shooter, target].iter().all(|x| (0.0..560.0).contains(x)) || !(-3.0..=3.0).contains(&wind)
    {
        return Err("invalid Worms position or wind".to_string());
    }
    // Search both directions using exactly the renderer's launch, gravity,
    // wind and terrain impact convention. Prefer direct damage, then proximity.
    let mut best: Option<(f64, i32, i32, usize)> = None;
    for angle in (5..=175).step_by(2) {
        for power in (10..=100).step_by(2) {
            if let Some(impact) =
                playground_worms_impact(&terrain, shooter, wind, angle as f64, power as f64)
            {
                let distance = (impact as f64 - target).abs();
                if best.is_none_or(|(old, ..)| distance < old) {
                    best = Some((distance, angle, power, impact));
                }
            }
        }
    }
    let (distance, angle, power, impact) =
        best.ok_or_else(|| "no Worms terrain impact found".to_string())?;
    Ok((
        "FIRE".to_string(),
        "alr-engine/worms.playground_trajectory",
        json!({ "angle": angle, "power": power, "impact_x": impact, "predicted_hit": distance < 42.0 }),
    ))
}

// ---------------------------------------------------------------------------
// Tetris — Dellacherie placement search over the engine board.
// ---------------------------------------------------------------------------

fn rotate(matrix: &[Vec<i64>]) -> Vec<Vec<i64>> {
    let height = matrix.len();
    let width = matrix.first().map(Vec::len).unwrap_or(0);
    let mut rotated = vec![vec![0i64; height]; width];
    for (r, row) in matrix.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            rotated[c][height - 1 - r] = *cell;
        }
    }
    rotated
}

fn rotate_unique(mut shape: Vec<Vec<i64>>) -> Vec<Vec<Vec<i64>>> {
    let mut rotations = vec![shape.clone()];
    for _ in 0..3 {
        shape = rotate(&shape);
        if !rotations.contains(&shape) {
            rotations.push(shape.clone());
        }
    }
    rotations
}

fn collides(grid: &[Vec<i64>], x: i32, y: i32, shape: &[Vec<i64>]) -> bool {
    for (r, row) in shape.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            if *cell == 0 {
                continue;
            }
            let nx = x + c as i32;
            let ny = y + r as i32;
            if !(0..10).contains(&nx) || ny >= 20 {
                return true;
            }
            if ny >= 0 && grid[ny as usize][nx as usize] != 0 {
                return true;
            }
        }
    }
    false
}

fn evaluate_grid(grid: &[Vec<i64>], landing_height: f32, lines: f32) -> f32 {
    let mut heights = [0i32; 10];
    for (c, height) in heights.iter_mut().enumerate() {
        for (r, row) in grid.iter().enumerate() {
            if row[c] != 0 {
                *height = (20 - r) as i32;
                break;
            }
        }
    }
    let total_height: i32 = heights.iter().sum();
    let mut holes = 0;
    for (c, _) in heights.iter().enumerate() {
        let mut above = false;
        for row in grid {
            if row[c] != 0 {
                above = true;
            } else if above {
                holes += 1;
            }
        }
    }
    let mut bumpiness = 0;
    for c in 0..9 {
        bumpiness += (heights[c] - heights[c + 1]).abs();
    }
    (-0.51 * total_height as f32) + (1.2 * lines * lines)
        - (0.85 * holes as f32)
        - (0.38 * bumpiness as f32)
        - (0.15 * landing_height)
}

fn decide_tetris(observation: &Value) -> Decision {
    let rows = array(observation, "grid")?;
    if rows.len() != 20
        || rows.iter().any(|row| {
            row.as_array().is_none_or(|cells| {
                cells.len() != 10
                    || cells
                        .iter()
                        .any(|cell| !matches!(cell.as_i64(), Some(0 | 1)))
            })
        })
    {
        return Err("invalid Tetris grid".to_string());
    }
    let mut grid = vec![vec![0i64; 10]; 20];
    for (r, row) in rows.iter().enumerate() {
        if r >= 20 {
            break;
        }
        if let Some(cells) = row.as_array() {
            for (c, cell) in cells.iter().enumerate() {
                if c < 10 && cell.as_i64().unwrap_or(0) != 0 {
                    grid[r][c] = 1;
                }
            }
        }
    }
    let shape: Vec<Vec<i64>> = array(observation, "shape")?
        .iter()
        .map(|row| {
            row.as_array()
                .map(|cells| {
                    cells
                        .iter()
                        .map(|c| if c.as_i64().unwrap_or(0) != 0 { 1 } else { 0 })
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    let piece_width = shape.first().map_or(0, Vec::len);
    if shape.is_empty()
        || shape.len() > 4
        || !(1..=4).contains(&piece_width)
        || shape.iter().any(|row| row.len() != piece_width)
        || !shape.iter().flatten().any(|cell| *cell != 0)
    {
        return Err("invalid Tetris piece shape".to_string());
    }
    let piece_y = integer(observation, "piece_y").unwrap_or(0);
    let piece_x = integer(observation, "piece_x").unwrap_or(3);
    if !(0..20).contains(&piece_y) || !(0..10).contains(&piece_x) {
        return Err("invalid Tetris piece position".to_string());
    }

    let rotations = rotate_unique(shape);
    if collides(&grid, piece_x, piece_y, &rotations[0]) {
        return Ok((
            "GAME_OVER".to_string(),
            "alr-engine/tetris.reachable_dellacherie",
            json!({"reason":"blocked_spawn"}),
        ));
    }
    // Each edge is exactly one renderer tick: one lateral move, clockwise
    // rotation or wait, then gravity. A blocked descent locks immediately.
    // The row strictly increases on nonterminal edges, bounding the search.
    let mut queue = VecDeque::from([(piece_x, piece_y, 0usize, Vec::<&str>::new())]);
    let mut visited = HashSet::from([(piece_x, piece_y, 0usize)]);
    let mut best: Option<(f32, i32, i32, usize, Vec<&str>)> = None;
    while let Some((x, y, index, path)) = queue.pop_front() {
        for (column, next_index, action) in [
            (x, index, "STAY"),
            (x - 1, index, "MOVE_LEFT"),
            (x + 1, index, "MOVE_RIGHT"),
            (x, (index + 1) % rotations.len(), "ROTATE"),
        ] {
            let rotation = &rotations[next_index];
            if collides(&grid, column, y, rotation) {
                continue;
            }
            let mut steps = path.clone();
            steps.push(action);
            if !collides(&grid, column, y + 1, rotation) {
                if visited.insert((column, y + 1, next_index)) {
                    queue.push_back((column, y + 1, next_index, steps));
                }
                continue;
            }
            let mut simulated = grid.clone();
            for (r, row) in rotation.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    if *cell != 0 {
                        let ny = y + r as i32;
                        let nx = column + c as i32;
                        if (0..20).contains(&ny) && (0..10).contains(&nx) {
                            simulated[ny as usize][nx as usize] = 1;
                        }
                    }
                }
            }
            simulated.retain(|row| !row.iter().all(|cell| *cell != 0));
            let lines = 20 - simulated.len();
            for _ in 0..lines {
                simulated.insert(0, vec![0; 10]);
            }
            let landing_height = (20 - y) as f32;
            let score = evaluate_grid(&simulated, landing_height, lines as f32);
            if best.as_ref().is_none_or(|(old, ..)| score > *old) {
                best = Some((score, column, y, next_index, steps));
            }
        }
    }

    let Some((score, column, drop_y, index, steps)) = best else {
        return Ok((
            "GAME_OVER".to_string(),
            "alr-engine/tetris.reachable_dellacherie",
            json!({"reason":"no_legal_placement"}),
        ));
    };
    Ok((
        "PLACE".to_string(),
        "alr-engine/tetris.reachable_dellacherie",
        json!({
            "rotation": rotations[index],
            "column": column,
            "drop_y": drop_y,
            "score": score,
            "steps": steps,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_takes_an_adjacent_food_shortcut_without_crossing_the_tail() {
        let observation = json!({"width":28,"height":21,"head":{"x":0,"y":3},
            "direction":{"x":0,"y":1},"food":{"x":1,"y":3},
            "body":[{"x":0,"y":3},{"x":0,"y":2},{"x":0,"y":1}]});
        assert_eq!(decide_snake(&observation).unwrap().0, "RIGHT");
    }

    #[test]
    fn snake_cycle_closes_for_both_even_dimensions() {
        for (w, h) in [(28, 21), (21, 28), (4, 3), (3, 4)] {
            let cycle = build_snake_cycle(w, h);
            assert_eq!(cycle.len(), (w * h) as usize);
            assert_eq!(cycle.iter().collect::<HashSet<_>>().len(), cycle.len());
            for (a, b) in cycle.iter().zip(cycle.iter().cycle().skip(1)) {
                assert_eq!(
                    a.0.abs_diff(b.0) + a.1.abs_diff(b.1),
                    1,
                    "{w}x{h}: {a:?} -> {b:?}"
                );
            }
        }
    }

    #[test]
    fn snake_decides_a_legal_move() {
        let observation = json!({
            "width": 28,
            "height": 21,
            "head": {"x": 0, "y": 3},
            "direction": {"x": 0, "y": 1},
            "food": {"x": 10, "y": 10},
            "body": [{"x": 0, "y": 3}, {"x": 0, "y": 2}, {"x": 0, "y": 1}],
        });
        let (action, engine, payload) = decide_snake(&observation).expect("decision");
        assert!(["UP", "DOWN", "LEFT", "RIGHT"].contains(&action.as_str()));
        assert!(engine.starts_with("alr-engine/"));
        assert!(payload.get("next").is_some());
    }

    #[test]
    fn unknown_game_is_rejected() {
        assert!(decide("doom", &json!({}), 1).is_err());
    }

    #[test]
    fn pong_predicts_wall_reflection_instead_of_chasing_current_y() {
        let observation = json!({
            "ball_x": 136.0, "ball_y": 380.0, "ball_vx": -10.0, "ball_vy": 20.0,
            "paddle_y": 206.0, "right_paddle_y": 180.0,
            "height": 420.0, "width": 560.0, "paddle_height": 60.0, "paddle_speed": 9.0
        });
        let (action, _, payload) = decide_pong(&observation).unwrap();
        assert_eq!(action, "STAY");
        assert_eq!(payload["left_intercept_y"].as_f64(), Some(236.0));
        assert_eq!(payload["right_action"], "STAY");
    }

    #[test]
    fn fps_aims_at_off_center_targets_and_never_shoots_without_ammunition() {
        let mut observation = json!({
            "player": {"position":{"x":0.0,"y":1.6,"z":4.5},"pitch":0.0,"yaw":std::f32::consts::PI,"ammo":30},
            "targets": [{"id":7,"position":{"x":4.0,"y":2.6,"z":-6.0},"radius":0.45,"hp":100.0,"alive":true}]
        });
        let (action, _, payload) = decide_fps(&observation, 42).unwrap();
        assert_eq!(action, "AIM");
        assert_eq!(payload["target_id"], 7);
        observation["player"]["yaw"] = payload["yaw"].clone();
        observation["player"]["pitch"] = payload["pitch"].clone();
        assert_eq!(decide_fps(&observation, 42).unwrap().0, "SHOOT");
        observation["player"]["ammo"] = json!(0);
        assert_eq!(decide_fps(&observation, 42).unwrap().0, "STAY");
    }

    #[test]
    fn tetris_reports_no_legal_placement_without_inventing_a_default() {
        let observation = json!({"grid":vec![vec![1;10];20],"shape":[[1,1],[1,1]]});
        let (action, _, payload) = decide_tetris(&observation).unwrap();
        assert_eq!(action, "GAME_OVER");
        assert!(payload.get("rotation").is_none());
        assert!(decide_tetris(&json!({"grid":vec![vec![0;10];20],"shape":[[1,1],[1]]})).is_err());
    }

    #[test]
    fn tetris_cannot_cross_a_wall_to_reach_a_better_landing() {
        let mut grid = vec![vec![0i64; 10]; 20];
        for row in &mut grid {
            row[5] = 1;
        }
        grid[19][6..].fill(1);
        grid[19][7] = 0;
        let observation = json!({"grid":grid,"shape":[[1]],"piece_x":3,"piece_y":0});
        let (action, _, payload) = decide_tetris(&observation).unwrap();
        assert_eq!(action, "PLACE");
        assert!(payload["column"].as_i64().unwrap() < 5, "{payload}");
        assert!(payload["steps"]
            .as_array()
            .is_some_and(|steps| !steps.is_empty()));
    }

    #[test]
    fn tetris_cannot_escape_an_already_colliding_spawn() {
        let mut grid = vec![vec![0i64; 10]; 20];
        grid[0][3] = 1;
        let observation = json!({"grid":grid,"shape":[[1,1],[1,1]],"piece_x":3,"piece_y":0});
        assert_eq!(decide_tetris(&observation).unwrap().0, "GAME_OVER");
    }

    #[test]
    fn worms_prediction_hits_both_directions_on_renderer_terrain() {
        let terrain: Vec<f64> = (0..560)
            .map(|x| 330.0 + (x as f64 * 0.015).sin() * 35.0 + (x as f64 * 0.03).cos() * 15.0)
            .collect();
        for active in [0, 1] {
            for wind in [-3.0, 0.0, 3.0] {
                let observation = json!({
                    "terrain": terrain,
                    "worms": [{"x":70,"y":terrain[70],"hp":100,"angle":42,"power":58},{"x":470,"y":terrain[470],"hp":100,"angle":138,"power":55}],
                    "active_worm_idx": active, "wind": wind
                });
                let (action, _, payload) = decide_worms(&observation, 42).unwrap();
                assert_eq!(action, "FIRE");
                assert_eq!(
                    payload["predicted_hit"], true,
                    "{active} / {wind}: {payload}"
                );
                let target = if active == 0 { 470 } else { 70 };
                assert!((payload["impact_x"].as_i64().unwrap() - target).abs() < 42);
            }
        }
    }

    #[test]
    fn bomberman_does_not_plant_without_a_reachable_escape() {
        let observation = json!({
            "grid": [[2,2,2,2,2],[2,0,0,1,2],[2,2,2,2,2]],
            "player":{"x":2,"y":1,"alive":true,"bombs_available":1,"blast_radius":1},
            "enemies": [], "bombs": []
        });
        let (action, _, _) = decide_bomberman(&observation, 42).unwrap();
        assert_ne!(action, "PLACE_BOMB");
    }

    #[test]
    fn bomberman_does_not_move_into_an_imminent_blast() {
        let observation = json!({
            "grid": [[2,2,2,2,2],[2,0,0,0,2],[2,0,2,2,2],[2,2,2,2,2]],
            "player":{"x":2,"y":1,"alive":true,"bombs_available":0,"blast_radius":1},
            "enemies": [], "bombs": [{"x":2,"y":1,"timer":1,"blast_radius":1}]
        });
        let (action, _, payload) = decide_bomberman(&observation, 42).unwrap();
        assert_eq!(action, "STAY");
        assert_eq!(payload["escape_verified"], false);
    }

    #[test]
    fn bomberman_approaches_a_reachable_bomb_site() {
        let observation = json!({
            "grid": [[2,2,2,2,2,2],[2,0,0,0,1,2],[2,0,2,2,2,2],[2,0,2,2,2,2],[2,2,2,2,2,2]],
            "player":{"x":1,"y":1,"alive":true,"bombs_available":1,"blast_radius":1},
            "enemies": [], "bombs": []
        });
        let (action, _, _) = decide_bomberman(&observation, 42).unwrap();
        assert_eq!(action, "MOVE_RIGHT");
    }

    #[test]
    fn all_games_return_a_decision() {
        let snake = json!({
            "width": 28, "height": 21,
            "head": {"x": 0, "y": 3}, "direction": {"x": 0, "y": 1},
            "food": {"x": 10, "y": 10},
            "body": [{"x": 0, "y": 3}, {"x": 0, "y": 2}, {"x": 0, "y": 1}],
        });
        let dino = json!({
            "speed": 7.0, "dino_y": 0.0, "dino_velocity_y": 0.0,
            "is_ducking": false, "is_jumping": false,
            "nearest": {"distance": 80.0, "width": 24.0, "height": 44.0, "y": 0.0, "type": "SmallCactus"},
        });
        let pong = json!({"ball_x": 300.0, "ball_y": 200.0, "ball_vx": -8.0, "paddle_y": 150.0, "paddle_height": 60.0, "height": 420.0});
        let cards = json!({"player_cards": [10, 7], "dealer_cards": [9, 5]});
        let bomberman = json!({
            "grid": [[2,2,2],[2,0,2],[2,2,2]],
            "player": {"x":1,"y":1,"alive":true,"bombs_available":1,"max_bombs":1,"blast_radius":1,"score":0},
            "enemies": [], "bombs": [],
        });
        let fps = json!({
            "player": {"position":{"x":0.0,"y":1.6,"z":4.5},"pitch":0.0,"yaw":0.0,"crosshair_x":280.0,"crosshair_y":210.0,"ammo":30,"max_ammo":30,"hp":100.0,"score":0},
            "targets": [{"id":0,"position":{"x":0.0,"y":1.8,"z":-6.0},"radius":0.8,"hp":100.0,"max_hp":100.0,"alive":true}],
        });
        let terrain: Vec<f32> = (0..560)
            .map(|x| 330.0 + (x as f32 * 0.02).sin() * 20.0)
            .collect();
        let worms = json!({
            "terrain": terrain,
            "worms": [
                {"id":0,"team":0,"x":70.0,"y":330.0,"hp":100.0,"max_hp":100.0,"alive":true,"angle":45.0,"power":50.0},
                {"id":1,"team":1,"x":470.0,"y":330.0,"hp":100.0,"max_hp":100.0,"alive":true,"angle":135.0,"power":50.0}
            ],
            "active_worm_idx": 0, "wind": 0.0,
        });
        let tetris = json!({
            "grid": vec![vec![0i64; 10]; 20],
            "shape": vec![vec![1i64, 1], vec![1, 1]],
        });

        for (game, observation) in [
            ("snake", snake),
            ("dino", dino),
            ("pong", pong),
            ("cards", cards),
            ("bomberman", bomberman),
            ("fps", fps),
            ("worms", worms),
            ("tetris", tetris),
        ] {
            let (action, engine, _) = decide(game, &observation, 7)
                .unwrap_or_else(|error| panic!("{game} failed: {error}"));
            assert!(!action.is_empty(), "{game} returned an empty action");
            assert!(!engine.is_empty(), "{game} returned an empty engine id");
        }
    }
}
