use std::collections::{BTreeMap, VecDeque};
use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::crafting::{IngredientView, RECIPES, RecipeView, find_recipe};
use crate::pathfind::{find_path, within_reach};
use crate::types::{
    Creature, CreatureKind, ItemId, MAX_ACTION_QUEUE, Particle, QueuedAction, SPAWN_X,
    SURFACE_BASE, SoundCue, StationKind, SurvivalStats, TileId, WORLD_H, WORLD_W,
};
use crate::world::{World, biome_at_x, shortest_dx, wrap_x, wrap_x_f32};

const DAY_DURATION_SECS: f32 = 150.0;
const GRAVITY: f32 = 24.0;
const WALK_SPEED: f32 = 4.6;
const CLIMB_SPEED: f32 = 3.8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Player {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub facing: f32,
    pub anim_phase: f32,
    pub swing_phase: f32,
    pub sleeping: bool,
    pub has_fur_coat: bool,
    pub stats: SurvivalStats,
    pub inventory: BTreeMap<String, u32>,
    pub selected_item: Option<ItemId>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCounters {
    pub days_survived: u32,
    pub blocks_mined: u32,
    pub ores_smelted: u32,
    pub items_crafted: u32,
    pub deepest_depth: u32,
    pub mobs_defeated: u32,
    pub bench_tier: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSnapshot {
    pub world: World,
    pub player: Player,
    pub creatures: Vec<Creature>,
    pub time_of_day: f32,
    pub counters: RunCounters,
    pub next_creature_id: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventorySlotView {
    pub item_id: &'static str,
    pub name: &'static str,
    pub qty: u32,
    pub placeable: bool,
    pub edible: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HudSnapshot {
    pub day: u32,
    pub time_label: String,
    pub biome: &'static str,
    pub depth_m: i32,
    pub sleeping: bool,
    pub has_fur_coat: bool,
    pub health: u32,
    pub hunger: u32,
    pub energy: u32,
    pub happiness: u32,
    pub warmth: u32,
    pub queue_len: usize,
    pub work_progress: f32,
    pub active_station: Option<StationKind>,
    pub active_station_name: Option<&'static str>,
    pub recipes: Vec<RecipeView>,
    pub inventory: Vec<InventorySlotView>,
    pub selected_item: Option<&'static str>,
    pub selected_item_name: Option<&'static str>,
    pub counters: RunCounters,
    pub score_preview: u32,
    pub toast: Option<String>,
    pub game_over: bool,
}

pub struct Simulation {
    pub world: World,
    pub player: Player,
    pub creatures: Vec<Creature>,
    pub particles: Vec<Particle>,
    pub action_queue: VecDeque<QueuedAction>,
    pub active_path: Vec<(i32, i32)>,
    pub work_progress: f32,
    pub time_of_day: f32,
    pub counters: RunCounters,
    pub active_station: Option<StationKind>,
    pub toast: Option<String>,
    pub toast_timer: f32,
    pub sound_queue: Vec<SoundCue>,
    pub next_creature_id: u32,
    pub tick_accum: f32,
    pub game_over: bool,
    pub camera_x: f32,
    pub camera_y: f32,
    pub zoom: f32,
}

impl Simulation {
    pub fn new(seed: u32) -> Self {
        let world = World::generate(seed);
        let spawn_sy = world.surface_y[wrap_x(SPAWN_X)];
        let px = SPAWN_X as f32 + 1.5;
        let py = (spawn_sy - 1) as f32;

        let mut inventory = BTreeMap::new();
        inventory.insert(ItemId::Apple.id_str().to_owned(), 3);
        inventory.insert(ItemId::Torch.id_str().to_owned(), 4);
        inventory.insert(ItemId::Wood.id_str().to_owned(), 4);

        let player = Player {
            x: px,
            y: py,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            anim_phase: 0.0,
            swing_phase: 0.0,
            sleeping: false,
            has_fur_coat: false,
            stats: SurvivalStats::default(),
            inventory,
            selected_item: Some(ItemId::Torch),
        };

        let mut sim = Self {
            world,
            player,
            creatures: Vec::new(),
            particles: Vec::new(),
            action_queue: VecDeque::new(),
            active_path: Vec::new(),
            work_progress: 0.0,
            time_of_day: 0.35, // Bright classic morning right beside the Spawn Portal
            counters: RunCounters {
                days_survived: 1,
                ..RunCounters::default()
            },
            active_station: None,
            toast: Some("포털에서 시작합니다 · 블록·나무를 탭해 행동 큐를 쌓아보세요!".to_owned()),
            toast_timer: 5.0,
            sound_queue: Vec::new(),
            next_creature_id: 1,
            tick_accum: 0.0,
            game_over: false,
            camera_x: px,
            camera_y: py - 1.2,
            zoom: 1.0,
        };

        sim.spawn_initial_creatures();
        sim
    }

    pub fn to_save_json(&self) -> Result<String, serde_json::Error> {
        let snap = GameSnapshot {
            world: self.world.clone(),
            player: self.player.clone(),
            creatures: self.creatures.clone(),
            time_of_day: self.time_of_day,
            counters: self.counters.clone(),
            next_creature_id: self.next_creature_id,
        };
        serde_json::to_string(&snap)
    }

    pub fn from_save_json(raw: &str) -> Result<Self, serde_json::Error> {
        let mut snap: GameSnapshot = serde_json::from_str(raw)?;
        snap.world.recompute_derived();
        let cx = snap.player.x;
        let cy = snap.player.y - 1.2;
        Ok(Self {
            world: snap.world,
            player: snap.player,
            creatures: snap.creatures,
            particles: Vec::new(),
            action_queue: VecDeque::new(),
            active_path: Vec::new(),
            work_progress: 0.0,
            time_of_day: snap.time_of_day,
            counters: snap.counters,
            active_station: None,
            toast: Some("저장된 월드를 불러왔습니다".to_owned()),
            toast_timer: 3.0,
            sound_queue: Vec::new(),
            next_creature_id: snap.next_creature_id.max(1),
            tick_accum: 0.0,
            game_over: false,
            camera_x: cx,
            camera_y: cy,
            zoom: 1.0,
        })
    }

    pub fn day_brightness(&self) -> f32 {
        // 0.0 midnight, 0.25 dawn, 0.50 noon, 0.75 dusk
        let sun_alt = ((self.time_of_day - 0.25) * TAU).sin();
        ((sun_alt + 0.22) / 1.22).clamp(0.0, 1.0)
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(msg.into());
        self.toast_timer = 3.2;
    }

    pub fn clear_queue(&mut self) {
        self.action_queue.clear();
        self.active_path.clear();
        self.work_progress = 0.0;
        self.player.sleeping = false;
    }

    pub fn close_station(&mut self) {
        self.active_station = None;
    }

    pub fn select_item(&mut self, item_id_str: &str) {
        if let Some(item) = ItemId::from_id_str(item_id_str)
            && self.item_count(item) > 0
        {
            if let Some((hunger, hp, happy)) = item.food_restore() {
                self.consume_item(item, 1);
                self.player.stats.hunger = (self.player.stats.hunger + hunger).clamp(0.0, 100.0);
                self.player.stats.health = (self.player.stats.health + hp).clamp(0.0, 100.0);
                self.player.stats.happiness = (self.player.stats.happiness + happy).clamp(0.0, 100.0);
                self.sound_queue.push(SoundCue::Eat);
                self.set_toast(format!("{} 섭취!", item.display_name_ko()));
                return;
            }
            self.player.selected_item = Some(item);
        }
    }

    pub fn sleep_now(&mut self) {
        if self.game_over {
            return;
        }
        self.clear_queue();
        self.player.sleeping = true;
        self.sound_queue.push(SoundCue::Sleep);
        self.set_toast("휴식 중... (6배속 시간 진행)");
    }

    pub fn craft(&mut self, recipe_id: &str) -> bool {
        let Some(recipe) = find_recipe(recipe_id) else {
            return false;
        };
        if self.active_station != Some(recipe.station) {
            return false;
        }
        for &(item, req) in recipe.inputs {
            if self.item_count(item) < req {
                return false;
            }
        }
        for &(item, req) in recipe.inputs {
            self.consume_item(item, req);
        }

        if recipe.output == ItemId::FurCoat {
            self.player.has_fur_coat = true;
            self.set_toast("모피 외투 착용! 설산과 밤 추위를 견딜 수 있습니다.");
        } else {
            self.add_item(recipe.output, recipe.output_qty);
            if recipe.output.is_placeable() {
                self.player.selected_item = Some(recipe.output);
            }
            self.set_toast(format!(
                "{} x{} 제작 완료!",
                recipe.output.display_name_ko(),
                recipe.output_qty
            ));
        }

        self.counters.items_crafted = self.counters.items_crafted.saturating_add(1);
        if recipe.is_smelt {
            self.counters.ores_smelted = self.counters.ores_smelted.saturating_add(recipe.output_qty);
        }
        self.counters.bench_tier = self.counters.bench_tier.max(recipe.bench_tier_unlock);
        self.player.stats.happiness = (self.player.stats.happiness + 4.0).min(100.0);
        self.sound_queue.push(SoundCue::Craft);
        true
    }

    pub fn tap_tile(&mut self, world_tx: i32, world_ty: i32, place_mode: bool) {
        if self.game_over {
            return;
        }
        if world_ty < 1 || world_ty >= WORLD_H as i32 - 1 {
            return;
        }

        self.player.sleeping = false;
        let wx = wrap_x(world_tx) as i32;

        // 1. Check if tapping a creature first (attack/hunt).
        if let Some(cid) = self.find_creature_near(wx as f32 + 0.5, world_ty as f32 + 0.5, 1.35) {
            self.push_action(QueuedAction::Attack { creature_id: cid });
            return;
        }

        let tile = self.world.tile_at(wx, world_ty);

        // 2. Place mode with selected placeable item.
        if place_mode
            && let Some(item) = self.player.selected_item
            && self.item_count(item) > 0
            && item.is_placeable()
            && (item.place_backwall().is_some() || tile == TileId::Air)
        {
            self.push_action(QueuedAction::Place {
                tx: wx,
                ty: world_ty,
                item,
            });
            return;
        }

        // 3. Station interaction (Portal, Workbench, Campfire, Bed, Furnace).
        if let Some(station) = tile.station_kind() {
            self.push_action(QueuedAction::UseStation {
                tx: wx,
                ty: world_ty,
                station,
            });
            return;
        }

        // 4. Mine / harvest any mineable tile (trees, apples, dirt, stone, ores).
        if tile.is_mineable() {
            self.push_action(QueuedAction::Mine { tx: wx, ty: world_ty });
            return;
        }

        // 5. Otherwise find the nearest standable floor at or beneath tapped air tile.
        let mut stand_y = world_ty;
        while stand_y < WORLD_H as i32 - 2 && !self.world.is_standable(wx, stand_y) {
            stand_y += 1;
        }
        if self.world.is_standable(wx, stand_y) {
            self.push_action(QueuedAction::Move { tx: wx, ty: stand_y });
        }
    }

    pub fn step(&mut self, raw_dt: f32, manual_dx: f32, manual_dy: f32, manual_jump: bool) {
        let dt = raw_dt.clamp(0.0, 0.05);
        self.tick_accum += dt;

        if self.toast_timer > 0.0 {
            self.toast_timer -= dt;
            if self.toast_timer <= 0.0 {
                self.toast = None;
            }
        }

        if self.game_over {
            self.update_particles(dt);
            return;
        }

        // Manual WASD override cancels active queue & sleep cleanly.
        let manual_active = manual_dx.abs() > 0.05 || manual_dy.abs() > 0.05 || manual_jump;
        if manual_active {
            self.clear_queue();
            self.active_station = None;
        }

        // Sleep fast-forwards time 6x just like classic Blockheads!
        let time_scale = if self.player.sleeping { 6.0 } else { 1.0 };
        let prev_tod = self.time_of_day;
        self.time_of_day = (self.time_of_day + (dt * time_scale) / DAY_DURATION_SECS) % 1.0;
        if self.time_of_day < prev_tod {
            self.counters.days_survived = self.counters.days_survived.saturating_add(1);
            self.set_toast(format!("{}일차 아침이 밝았습니다!", self.counters.days_survived));
        }

        if manual_active {
            self.step_manual_movement(dt, manual_dx, manual_dy, manual_jump);
        } else if self.player.sleeping {
            self.step_sleeping(dt * time_scale);
        } else {
            self.step_action_queue(dt);
        }

        self.apply_player_physics(dt, manual_dy);
        self.update_survival_stats(dt, time_scale);
        self.update_creatures(dt);
        self.update_particles(dt);

        // Track deepest underground depth reached.
        let sy = self.world.surface_y[wrap_x(self.player.x.floor() as i32)];
        let depth = (self.player.y.floor() as i32 - sy).max(0) as u32;
        if depth > self.counters.deepest_depth {
            self.counters.deepest_depth = depth;
        }

        // Smooth camera follow across spherical wrap boundary.
        let cam_dx = shortest_dx(self.camera_x, self.player.x);
        self.camera_x = wrap_x_f32(self.camera_x + cam_dx * (1.0 - (-8.0 * dt).exp()));
        self.camera_y += (self.player.y - 1.1 - self.camera_y) * (1.0 - (-8.0 * dt).exp());
    }

    pub fn take_sound_cues(&mut self) -> Vec<SoundCue> {
        std::mem::take(&mut self.sound_queue)
    }

    pub fn hud_snapshot(&self) -> HudSnapshot {
        let px = self.player.x.floor() as i32;
        let py = self.player.y.floor() as i32;
        let biome = biome_at_x(px);
        let sy = self.world.surface_y[wrap_x(px)];
        let depth_m = py - sy;

        let total_minutes = (self.time_of_day * 24.0 * 60.0) as u32;
        let hh = (total_minutes / 60) % 24;
        let mm = total_minutes % 60;
        let period = if (6..18).contains(&hh) { "낮" } else { "밤" };
        let time_label = format!("{period} {hh:02}:{mm:02}");

        let inventory: Vec<InventorySlotView> = ItemId::all()
            .iter()
            .copied()
            .filter_map(|item| {
                let qty = self.item_count(item);
                if qty == 0 {
                    return None;
                }
                Some(InventorySlotView {
                    item_id: item.id_str(),
                    name: item.display_name_ko(),
                    qty,
                    placeable: item.is_placeable(),
                    edible: item.food_restore().is_some(),
                    selected: self.player.selected_item == Some(item),
                })
            })
            .collect();

        let recipes = match self.active_station {
            Some(station) => RECIPES
                .iter()
                .filter(|r| r.station == station)
                .map(|r| {
                    let inputs: Vec<IngredientView> = r
                        .inputs
                        .iter()
                        .map(|&(item, required)| IngredientView {
                            item_id: item.id_str(),
                            name: item.display_name_ko(),
                            required,
                            have: self.item_count(item),
                        })
                        .collect();
                    let can_craft = inputs.iter().all(|ing| ing.have >= ing.required);
                    RecipeView {
                        id: r.id,
                        station: r.station,
                        output_id: r.output.id_str(),
                        output_name: r.output.display_name_ko(),
                        output_qty: r.output_qty,
                        inputs,
                        can_craft,
                    }
                })
                .collect(),
            None => Vec::new(),
        };

        let score_preview = self.preview_score();

        HudSnapshot {
            day: self.counters.days_survived,
            time_label,
            biome: biome.display_name_ko(),
            depth_m,
            sleeping: self.player.sleeping,
            has_fur_coat: self.player.has_fur_coat,
            health: self.player.stats.health.round() as u32,
            hunger: self.player.stats.hunger.round() as u32,
            energy: self.player.stats.energy.round() as u32,
            happiness: self.player.stats.happiness.round() as u32,
            warmth: self.player.stats.warmth.round() as u32,
            queue_len: self.action_queue.len(),
            work_progress: self.work_progress,
            active_station: self.active_station,
            active_station_name: self.active_station.map(StationKind::display_name_ko),
            recipes,
            inventory,
            selected_item: self.player.selected_item.map(ItemId::id_str),
            selected_item_name: self.player.selected_item.map(ItemId::display_name_ko),
            counters: self.counters.clone(),
            score_preview,
            toast: self.toast.clone(),
            game_over: self.game_over,
        }
    }

    pub fn preview_score(&self) -> u32 {
        self.counters
            .days_survived
            .saturating_mul(250)
            .saturating_add(self.counters.blocks_mined.saturating_mul(2))
            .saturating_add(self.counters.ores_smelted.saturating_mul(40))
            .saturating_add(self.counters.items_crafted.saturating_mul(35))
            .saturating_add(self.counters.deepest_depth.saturating_mul(15))
            .saturating_add(self.counters.mobs_defeated.saturating_mul(120))
            .saturating_add(self.counters.bench_tier.saturating_mul(300))
    }

    pub fn item_count(&self, item: ItemId) -> u32 {
        self.player.inventory.get(item.id_str()).copied().unwrap_or(0)
    }

    fn add_item(&mut self, item: ItemId, qty: u32) {
        if qty == 0 {
            return;
        }
        let entry = self.player.inventory.entry(item.id_str().to_owned()).or_insert(0);
        *entry = entry.saturating_add(qty);
    }

    fn consume_item(&mut self, item: ItemId, qty: u32) {
        let key = item.id_str();
        if let Some(count) = self.player.inventory.get_mut(key) {
            *count = count.saturating_sub(qty);
            if *count == 0 {
                self.player.inventory.remove(key);
                if self.player.selected_item == Some(item) {
                    self.player.selected_item = None;
                }
            }
        }
    }

    fn best_tool_speed(&self, tile: TileId) -> f32 {
        let mut best = 1.0_f32;
        for &item in ItemId::all() {
            if self.item_count(item) > 0 {
                best = best.max(item.mining_speed_for(tile));
            }
        }
        best
    }

    fn best_attack_damage(&self) -> f32 {
        let mut best = 6.0_f32;
        for &item in ItemId::all() {
            if self.item_count(item) > 0 {
                best = best.max(item.attack_damage());
            }
        }
        best
    }

    fn push_action(&mut self, action: QueuedAction) {
        if self.action_queue.len() >= MAX_ACTION_QUEUE {
            self.set_toast("행동 큐가 가득 찼습니다 (최대 12개)");
            return;
        }
        if self.action_queue.back() == Some(&action) {
            return;
        }
        self.action_queue.push_back(action);
    }

    fn step_manual_movement(&mut self, dt: f32, dx: f32, dy: f32, jump: bool) {
        self.player.vx = dx * WALK_SPEED;
        if dx.abs() > 0.05 {
            self.player.facing = dx.signum();
            self.player.anim_phase += dt * 9.0;
        }

        let px = self.player.x.floor() as i32;
        let py = self.player.y.floor() as i32;
        let on_ladder = self.world.tile_at(px, py).is_climbable()
            || self.world.tile_at(px, py - 1).is_climbable();

        if on_ladder && dy.abs() > 0.05 {
            self.player.vy = dy * CLIMB_SPEED;
        } else if jump && self.is_player_grounded() {
            self.player.vy = -8.6;
        }
    }

    fn step_sleeping(&mut self, scaled_dt: f32) {
        self.player.vx = 0.0;
        self.player.stats.energy = (self.player.stats.energy + scaled_dt * 4.5).min(100.0);
        self.player.stats.health = (self.player.stats.health + scaled_dt * 1.4).min(100.0);
        self.player.stats.happiness = (self.player.stats.happiness + scaled_dt * 1.2).min(100.0);
        if self.player.stats.energy >= 99.0 {
            self.player.sleeping = false;
            self.set_toast("푹 자고 일어났습니다!");
        }
    }

    fn step_action_queue(&mut self, dt: f32) {
        let Some(&action) = self.action_queue.front() else {
            self.player.vx *= (1.0 - 12.0 * dt).max(0.0);
            self.player.swing_phase = (self.player.swing_phase - dt * 6.0).max(0.0);
            return;
        };

        let (target_x, target_y, reach) = match action {
            QueuedAction::Move { tx, ty } => (tx, ty, 0),
            QueuedAction::Mine { tx, ty } => {
                if !self.world.tile_at(tx, ty).is_mineable() {
                    self.finish_front_action();
                    return;
                }
                (tx, ty, 2)
            }
            QueuedAction::Place { tx, ty, item } => {
                if self.item_count(item) == 0 {
                    self.finish_front_action();
                    return;
                }
                (tx, ty, 2)
            }
            QueuedAction::UseStation { tx, ty, .. } => (tx, ty, 2),
            QueuedAction::Attack { creature_id } => {
                let Some(creature) = self.creatures.iter().find(|c| c.id == creature_id) else {
                    self.finish_front_action();
                    return;
                };
                (creature.x.floor() as i32, creature.y.floor() as i32, 2)
            }
        };

        let px = self.player.x.floor() as i32;
        let py = self.player.y.floor() as i32;

        if !within_reach(px, py, target_x, target_y, reach) {
            if self.active_path.is_empty() {
                match find_path(&self.world, px, py, target_x, target_y, reach) {
                    Some(path) if !path.is_empty() => {
                        self.active_path = path;
                    }
                    _ => {
                        self.set_toast("도달할 수 없는 위치입니다");
                        self.finish_front_action();
                        return;
                    }
                }
            }
            self.follow_active_path(dt);
            return;
        }

        // Arrived within reach — execute the queued action.
        self.active_path.clear();
        self.player.vx = 0.0;
        let face_dx = shortest_dx(self.player.x, target_x as f32 + 0.5);
        if face_dx.abs() > 0.1 {
            self.player.facing = face_dx.signum();
        }

        match action {
            QueuedAction::Move { .. } => {
                self.finish_front_action();
            }
            QueuedAction::UseStation { station, .. } => {
                if station == StationKind::Bed {
                    self.finish_front_action();
                    self.sleep_now();
                } else {
                    self.active_station = Some(station);
                    self.set_toast(format!("{} 열림", station.display_name_ko()));
                    self.finish_front_action();
                }
            }
            QueuedAction::Place { tx, ty, item } => {
                let mut placed = false;
                if let Some(bw) = item.place_backwall() {
                    self.world.set_backwall(tx, ty, bw);
                    placed = true;
                } else if let Some(tile) = item.place_tile()
                    && self.world.tile_at(tx, ty) == TileId::Air
                {
                    // Avoid trapping the player inside their own solid block.
                    let overlaps_player = (tx == px && (ty == py || ty == py - 1)) && tile.is_solid();
                    if !overlaps_player {
                        self.world.set_tile(tx, ty, tile);
                        placed = true;
                    }
                }
                if placed {
                    self.consume_item(item, 1);
                    self.world.recompute_derived();
                    self.sound_queue.push(SoundCue::Place);
                }
                self.finish_front_action();
            }
            QueuedAction::Mine { tx, ty } => {
                let tile = self.world.tile_at(tx, ty);
                if !tile.is_mineable() {
                    self.finish_front_action();
                    return;
                }
                let happiness_mult = 0.65 + (self.player.stats.happiness / 100.0) * 0.55;
                let energy_mult = if self.player.stats.energy < 15.0 { 0.55 } else { 1.0 };
                let speed = self.best_tool_speed(tile) * happiness_mult * energy_mult;
                let prev_step = (self.work_progress * 3.0).floor() as i32;
                self.work_progress += (dt * speed) / tile.hardness();
                self.player.swing_phase = (self.player.swing_phase + dt * 10.0) % TAU;

                let cur_step = (self.work_progress * 3.0).floor() as i32;
                if cur_step > prev_step {
                    self.sound_queue.push(if tile.is_rock() {
                        SoundCue::MineStone
                    } else {
                        SoundCue::MineWood
                    });
                    self.spawn_break_particles(tx as f32 + 0.5, ty as f32 + 0.5, tile, 4);
                }

                if self.work_progress >= 1.0 {
                    self.world.set_tile(tx, ty, TileId::Air);
                    self.world.recompute_derived();
                    if let Some((drop_item, qty)) = tile.drop_item() {
                        self.add_item(drop_item, qty);
                    }
                    self.counters.blocks_mined = self.counters.blocks_mined.saturating_add(1);
                    self.player.stats.energy = (self.player.stats.energy - 0.85).max(0.0);
                    self.spawn_break_particles(tx as f32 + 0.5, ty as f32 + 0.5, tile, 10);
                    self.sound_queue.push(SoundCue::Break);
                    self.finish_front_action();
                }
            }
            QueuedAction::Attack { creature_id } => {
                self.work_progress += dt * 2.4;
                self.player.swing_phase = (self.player.swing_phase + dt * 12.0) % TAU;
                if self.work_progress >= 1.0 {
                    self.work_progress = 0.0;
                    let dmg = self.best_attack_damage();
                    let mut killed_kind = None;
                    let mut hit_pos = None;
                    if let Some(c) = self.creatures.iter_mut().find(|c| c.id == creature_id) {
                        c.hp -= dmg;
                        c.hurt_flash = 0.25;
                        hit_pos = Some((c.x, c.y));
                        if c.hp <= 0.0 {
                            killed_kind = Some(c.kind);
                        }
                    }
                    if let Some((hx, hy)) = hit_pos {
                        self.sound_queue.push(SoundCue::HitMob);
                        for _ in 0..7 {
                            self.particles.push(Particle {
                                x: hx,
                                y: hy - 0.3,
                                vx: ((self.tick_accum * 37.0).sin()) * 2.5,
                                vy: -2.2,
                                life: 0.35,
                                max_life: 0.35,
                                color: [0.95, 0.32, 0.28, 1.0],
                                size: 0.16,
                            });
                        }
                    }
                    if let Some(kind) = killed_kind {
                        self.creatures.retain(|c| c.id != creature_id);
                        self.counters.mobs_defeated = self.counters.mobs_defeated.saturating_add(1);
                        match kind {
                            CreatureKind::Dodo => {
                                self.add_item(ItemId::RawMeat, 2);
                                self.add_item(ItemId::Feather, 2);
                                self.set_toast("도도새 사냥! 생 도도고기 · 깃털 획득");
                            }
                            CreatureKind::Scorpion => {
                                self.add_item(ItemId::CopperOre, 2);
                                self.set_toast("사막 전갈 처치! 구리 원석 획득");
                            }
                            CreatureKind::CaveTroll => {
                                self.add_item(ItemId::GoldOre, 2);
                                self.add_item(ItemId::Diamond, 1);
                                self.set_toast("동굴 트롤 처치! 금 · 다이아몬드 획득!");
                            }
                        }
                        self.finish_front_action();
                    }
                }
            }
        }
    }

    fn finish_front_action(&mut self) {
        self.action_queue.pop_front();
        self.active_path.clear();
        self.work_progress = 0.0;
    }

    fn follow_active_path(&mut self, dt: f32) {
        let Some(&(nx, ny)) = self.active_path.first() else {
            return;
        };
        let target_x = nx as f32 + 0.5;
        let target_y = ny as f32 + 0.02;
        let dx = shortest_dx(self.player.x, target_x);
        let dy = target_y - self.player.y;

        if dx.abs() < 0.18 && dy.abs() < 0.35 {
            self.active_path.remove(0);
            return;
        }

        if dx.abs() > 0.06 {
            self.player.vx = dx.signum() * WALK_SPEED;
            self.player.facing = dx.signum();
            self.player.anim_phase += dt * 9.0;
        } else {
            self.player.vx = 0.0;
        }

        let px = self.player.x.floor() as i32;
        let py = self.player.y.floor() as i32;
        let on_ladder = self.world.tile_at(px, py).is_climbable()
            || self.world.tile_at(px, py - 1).is_climbable();

        if on_ladder && dy.abs() > 0.1 {
            self.player.vy = dy.signum() * CLIMB_SPEED;
        } else if dy < -0.35 && self.is_player_grounded() {
            self.player.vy = -8.4;
        }
    }

    fn is_player_grounded(&self) -> bool {
        let px = self.player.x.floor() as i32;
        let below = (self.player.y + 0.12).floor() as i32;
        self.world.tile_at(px, below).is_solid()
    }

    fn apply_player_physics(&mut self, dt: f32, manual_dy: f32) {
        let px = self.player.x.floor() as i32;
        let py = self.player.y.floor() as i32;
        let on_ladder = self.world.tile_at(px, py).is_climbable()
            || self.world.tile_at(px, py - 1).is_climbable();

        // Horizontal motion + automatic 1-block classic Blockheads step-up
        let next_x = wrap_x_f32(self.player.x + self.player.vx * dt);
        let ntx = next_x.floor() as i32;
        let feet_y = self.player.y.floor() as i32;
        let blocked_feet = self.world.tile_at(ntx, feet_y).is_solid();
        let blocked_head = self.world.tile_at(ntx, feet_y - 1).is_solid();

        if !blocked_feet && !blocked_head {
            self.player.x = next_x;
        } else if blocked_feet
            && !self.world.tile_at(ntx, feet_y - 1).is_solid()
            && !self.world.tile_at(ntx, feet_y - 2).is_solid()
            && self.is_player_grounded()
        {
            // Step up smoothly onto 1-block ledge
            self.player.x = next_x;
            self.player.y = (feet_y - 1) as f32 + 0.05;
            self.player.vy = 0.0;
        } else {
            self.player.vx = 0.0;
        }

        // Vertical motion & gravity
        if on_ladder && manual_dy.abs() < 0.05 && self.active_path.is_empty() {
            self.player.vy *= 0.7;
        } else if !on_ladder {
            self.player.vy = (self.player.vy + GRAVITY * dt).min(15.0);
        }

        let next_y = (self.player.y + self.player.vy * dt).clamp(2.0, (WORLD_H - 2) as f32);
        let cur_tx = self.player.x.floor() as i32;
        if self.player.vy >= 0.0 {
            let below_y = (next_y + 0.02).floor() as i32;
            if self.world.tile_at(cur_tx, below_y).is_solid() {
                self.player.y = below_y as f32 - 0.02;
                self.player.vy = 0.0;
            } else {
                self.player.y = next_y;
            }
        } else {
            let head_y = (next_y - 1.55).floor() as i32;
            if self.world.tile_at(cur_tx, head_y).is_solid() {
                self.player.vy = 0.0;
            } else {
                self.player.y = next_y;
            }
        }
    }

    fn update_survival_stats(&mut self, dt: f32, time_scale: f32) {
        let scaled = dt * time_scale;
        let px = self.player.x.floor() as i32;
        let py = self.player.y.floor() as i32;

        // 1. Hunger & Energy gentle classic drain
        self.player.stats.hunger = (self.player.stats.hunger - scaled * 0.24).max(0.0);
        if !self.player.sleeping {
            let energy_drain = if self.player.vx.abs() > 0.2 { 0.22 } else { 0.08 };
            self.player.stats.energy = (self.player.stats.energy - scaled * energy_drain).max(0.0);
        }

        // 2. Ambient Warmth: Biome + Altitude + Day/Night + Shelter Backwall + Nearby Fire + Fur Coat
        let biome = biome_at_x(px);
        let day_b = self.day_brightness();
        let altitude_chill = ((SURFACE_BASE - py).max(0) as f32) * 1.4;
        let night_chill = (1.0 - day_b) * 26.0;
        let sheltered = self.world.backwall_at(px, py).provides_shelter()
            || self.world.backwall_at(px, py - 1).provides_shelter();

        let mut nearby_heat = 0.0_f32;
        for dy in -6..=6 {
            for dx in -6..=6 {
                let tile = self.world.tile_at(px + dx, py + dy);
                if let Some((rad, bonus)) = tile.heat_radius() {
                    let dist = ((dx * dx + dy * dy) as f32).sqrt();
                    if dist <= rad {
                        nearby_heat = nearby_heat.max(bonus * (1.0 - dist / (rad + 1.0)));
                    }
                }
            }
        }

        let coat_bonus = if self.player.has_fur_coat { 26.0 } else { 0.0 };
        let shelter_bonus = if sheltered { 14.0 } else { 0.0 };
        let target_warmth = (78.0 + biome.base_temp_offset() - altitude_chill - night_chill
            + nearby_heat
            + coat_bonus
            + shelter_bonus)
            .clamp(8.0, 100.0);

        self.player.stats.warmth += (target_warmth - self.player.stats.warmth) * (scaled * 0.18).min(1.0);

        // 3. Happiness responds to hunger, energy, warmth, and shelter
        let comfort = (self.player.stats.hunger * 0.35
            + self.player.stats.energy * 0.30
            + self.player.stats.warmth * 0.35
            + if sheltered { 10.0 } else { 0.0 })
            .clamp(10.0, 100.0);
        self.player.stats.happiness += (comfort - self.player.stats.happiness) * (scaled * 0.08).min(1.0);

        // 4. Health regeneration or hazard drain
        if self.player.stats.hunger <= 2.0 || self.player.stats.warmth <= 12.0 {
            self.player.stats.health = (self.player.stats.health - scaled * 1.4).max(0.0);
        } else if self.player.stats.hunger > 55.0 && self.player.stats.warmth > 45.0 {
            self.player.stats.health = (self.player.stats.health + scaled * 0.45).min(100.0);
        }

        if self.player.stats.health <= 0.0 {
            self.game_over = true;
            self.clear_queue();
            self.set_toast("블록헤드가 쓰러졌습니다 · 생존 점수를 랭킹에 등록해보세요!");
        }
    }

    fn spawn_initial_creatures(&mut self) {
        // Welcoming Dodos in temperate meadows around Spawn Portal
        for offset in [-14, -9, 9, 15, 24, -22] {
            let x = wrap_x(SPAWN_X + offset) as i32;
            let sy = self.world.surface_y[x as usize];
            self.spawn_creature(CreatureKind::Dodo, x as f32 + 0.5, (sy - 1) as f32);
        }

        // Scorpions patrolling the Desert biome (x = 34..72)
        for x in [38, 52, 66] {
            let sy = self.world.surface_y[x];
            self.spawn_creature(CreatureKind::Scorpion, x as f32 + 0.5, (sy - 1) as f32);
        }

        // Cave Trolls lurking in deep dark caves
        let mut placed_trolls = 0;
        for x in (10..WORLD_W).step_by(22) {
            if placed_trolls >= 5 {
                break;
            }
            let sy = self.world.surface_y[x];
            for y in (sy + 14)..(WORLD_H as i32 - 8) {
                if self.world.is_standable(x as i32, y) {
                    self.spawn_creature(CreatureKind::CaveTroll, x as f32 + 0.5, y as f32);
                    placed_trolls += 1;
                    break;
                }
            }
        }
    }

    fn spawn_creature(&mut self, kind: CreatureKind, x: f32, y: f32) {
        let id = self.next_creature_id;
        self.next_creature_id += 1;
        self.creatures.push(Creature {
            id,
            kind,
            x: wrap_x_f32(x),
            y,
            vx: 0.0,
            facing: 1.0,
            hp: kind.max_hp(),
            wander_timer: 1.5,
            attack_cooldown: 0.0,
            hurt_flash: 0.0,
        });
    }

    fn find_creature_near(&self, x: f32, y: f32, radius: f32) -> Option<u32> {
        self.creatures
            .iter()
            .find(|c| {
                let dx = shortest_dx(c.x, x);
                let dy = c.y - y;
                dx * dx + dy * dy <= radius * radius
            })
            .map(|c| c.id)
    }

    fn update_creatures(&mut self, dt: f32) {
        let px = self.player.x;
        let py = self.player.y;
        let mut player_damage = 0.0_f32;

        for idx in 0..self.creatures.len() {
            let c = &mut self.creatures[idx];
            c.hurt_flash = (c.hurt_flash - dt).max(0.0);
            c.attack_cooldown = (c.attack_cooldown - dt).max(0.0);
            c.wander_timer -= dt;

            let dx_to_player = shortest_dx(c.x, px);
            let dy_to_player = py - c.y;
            let dist_sq = dx_to_player * dx_to_player + dy_to_player * dy_to_player;

            if c.kind.is_hostile() && dist_sq < 42.0 && dy_to_player.abs() < 4.0 {
                // Chase player gently unless bright torchlight repels a Cave Troll.
                let cx = c.x.floor() as i32;
                let cy = c.y.floor() as i32;
                let torch_here = self.world.block_light[cy.clamp(0, WORLD_H as i32 - 1) as usize * WORLD_W + wrap_x(cx)];
                if c.kind == CreatureKind::CaveTroll && torch_here >= 11 {
                    c.vx = -dx_to_player.signum() * 1.4;
                } else {
                    let speed = if c.kind == CreatureKind::Scorpion { 2.2 } else { 1.75 };
                    c.vx = dx_to_player.signum() * speed;
                }
                if dist_sq < 1.25 && c.attack_cooldown <= 0.0 {
                    c.attack_cooldown = 1.4;
                    player_damage += if c.kind == CreatureKind::CaveTroll { 14.0 } else { 8.0 };
                }
            } else if c.wander_timer <= 0.0 {
                c.wander_timer = 1.6 + ((c.id as f32 * 0.73 + self.tick_accum).sin().abs() * 2.5);
                let dir_roll = ((c.id as f32 * 3.1 + self.tick_accum * 2.0).sin() * 10.0) as i32 % 3;
                c.vx = match dir_roll {
                    1 | -2 => 1.15,
                    -1 | 2 => -1.15,
                    _ => 0.0,
                };
            }

            if c.vx.abs() > 0.05 {
                c.facing = c.vx.signum();
            }

            let next_x = wrap_x_f32(c.x + c.vx * dt);
            let ntx = next_x.floor() as i32;
            let cy = c.y.floor() as i32;
            if !self.world.tile_at(ntx, cy).is_solid() && self.world.tile_at(ntx, cy + 1).is_solid() {
                c.x = next_x;
            } else if self.world.tile_at(ntx, cy).is_solid()
                && !self.world.tile_at(ntx, cy - 1).is_solid()
                && !self.world.tile_at(ntx, cy - 2).is_solid()
            {
                c.x = next_x;
                c.y = (cy - 1) as f32;
            } else {
                c.vx = -c.vx;
            }

            // Keep grounded on terrain
            let cur_tx = c.x.floor() as i32;
            let cur_ty = c.y.floor() as i32;
            if !self.world.tile_at(cur_tx, cur_ty + 1).is_solid() && cur_ty + 1 < WORLD_H as i32 - 2 {
                c.y += dt * 6.0;
            }
        }

        if player_damage > 0.0 {
            self.player.stats.health = (self.player.stats.health - player_damage).max(0.0);
            self.player.sleeping = false;
            self.sound_queue.push(SoundCue::Hurt);
            self.set_toast("몬스터에게 공격받았습니다! 클릭해 반격하거나 횃불을 설치하세요.");
        }
    }

    fn spawn_break_particles(&mut self, x: f32, y: f32, tile: TileId, count: usize) {
        let color = match tile {
            TileId::Grass | TileId::Leaves | TileId::AppleLeaves | TileId::PineLeaves => [0.32, 0.65, 0.25, 1.0],
            TileId::Dirt | TileId::WoodTrunk | TileId::WoodPlank => [0.55, 0.36, 0.21, 1.0],
            TileId::Sand => [0.85, 0.77, 0.52, 1.0],
            TileId::Snow => [0.92, 0.96, 1.0, 1.0],
            TileId::GoldOre => [0.95, 0.78, 0.24, 1.0],
            TileId::DiamondOre => [0.35, 0.88, 0.96, 1.0],
            _ => [0.58, 0.60, 0.64, 1.0],
        };
        for i in 0..count {
            let angle = (i as f32 / count.max(1) as f32) * TAU + self.tick_accum;
            self.particles.push(Particle {
                x: wrap_x_f32(x),
                y,
                vx: angle.cos() * 2.4,
                vy: -1.8 - angle.sin().abs() * 2.2,
                life: 0.42,
                max_life: 0.42,
                color,
                size: 0.14,
            });
        }
    }

    fn update_particles(&mut self, dt: f32) {
        for p in &mut self.particles {
            p.life -= dt;
            p.vy += 9.5 * dt;
            p.x = wrap_x_f32(p.x + p.vx * dt);
            p.y += p.vy * dt;
        }
        self.particles.retain(|p| p.life > 0.0);
    }
}
