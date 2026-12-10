mod atlas;
mod atlas_sprites;
mod atlas_stations;
mod atlas_terrain;
mod renderer;
mod renderer_entities;
mod sky;

use game_blockheads_core::crafting::CoinExchangeMode;
use game_blockheads_core::ids::{ItemId, TilePos, VehicleId};
use game_blockheads_core::power::VehicleAction;
use game_blockheads_core::rules::CustomRules;
use game_blockheads_core::sim::Simulation;
use game_blockheads_core::types::{EquipSlot, ManualInput, TapMode};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::renderer::{MAX_ZOOM, MIN_ZOOM, WgpuRenderer};

const MAX_PAN_TILES: f32 = 64.0;
const MAX_PAN_PX: f32 = 4096.0;

#[wasm_bindgen]
pub struct BlockheadsEngine {
    sim: Simulation,
    renderer: WgpuRenderer,
}

#[wasm_bindgen]
impl BlockheadsEngine {
    pub async fn create(
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
        seed: u32,
        saved_json: Option<String>,
        custom_rules_json: Option<String>,
    ) -> Result<BlockheadsEngine, JsValue> {
        let resolved_w = if width == 0 {
            canvas.width().max(1)
        } else {
            width
        };
        let resolved_h = if height == 0 {
            canvas.height().max(1)
        } else {
            height
        };
        let renderer = WgpuRenderer::new(canvas, resolved_w, resolved_h)
            .await
            .map_err(|err| JsValue::from_str(&err))?;

        let rules = parse_custom_rules(custom_rules_json.as_deref())?;
        let sim = saved_json
            .as_deref()
            .filter(|raw| !raw.trim().is_empty())
            .and_then(|raw| Simulation::from_save_json(raw).ok())
            .unwrap_or_else(|| Simulation::new(seed, rules));

        Ok(Self { sim, renderer })
    }

    pub fn backend_name(&self) -> String {
        self.renderer.backend_name().to_owned()
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    pub fn set_reduced_motion(&mut self, enabled: bool) {
        self.renderer.set_reduced_motion(enabled);
    }

    pub fn reduced_motion(&self) -> bool {
        self.renderer.reduced_motion()
    }

    pub fn step_and_render(
        &mut self,
        dt: f32,
        manual_dx: f32,
        manual_dy: f32,
        manual_jump: bool,
        manual_fly_up: Option<bool>,
    ) {
        let safe_dt = sanitize_dt(dt);
        if safe_dt > 0.0 {
            self.sim.step(
                safe_dt,
                ManualInput {
                    dx: sanitize_axis(manual_dx),
                    dy: sanitize_axis(manual_dy),
                    jump: manual_jump,
                    fly_up: manual_fly_up.unwrap_or(false),
                },
            );
        }
        self.renderer.render(&self.sim);
    }

    pub fn render_only(&mut self) {
        self.renderer.render(&self.sim);
    }

    pub fn tap_canvas(&mut self, norm_x: f32, norm_y: f32, place_mode: bool) {
        let Some(nx) = sanitize_norm(norm_x) else {
            return;
        };
        let Some(ny) = sanitize_norm(norm_y) else {
            return;
        };
        let (tx, ty) = self.renderer.screen_to_world(&self.sim, nx, ny);
        self.tap_tile(tx, ty, place_mode);
    }

    pub fn tap_tile(&mut self, tx: i32, ty: i32, place_mode: bool) {
        let mode = if place_mode {
            TapMode::Place
        } else {
            TapMode::Action
        };
        self.sim.tap_tile(tx, ty, mode);
    }

    pub fn pan_camera(&mut self, dx_tiles: f32, dy_tiles: f32) {
        let Some(dx) = sanitize_pan(dx_tiles, MAX_PAN_TILES) else {
            return;
        };
        let Some(dy) = sanitize_pan(dy_tiles, MAX_PAN_TILES) else {
            return;
        };
        self.sim.pan_camera(dx, dy);
    }

    pub fn pan_camera_px(&mut self, dx_px: f32, dy_px: f32) {
        let Some(px) = sanitize_pan(dx_px, MAX_PAN_PX) else {
            return;
        };
        let Some(py) = sanitize_pan(dy_px, MAX_PAN_PX) else {
            return;
        };
        let tile_px = self.renderer.tile_pixel_size(self.sim.zoom).max(1.0);
        self.pan_camera(-px / tile_px, -py / tile_px);
    }

    pub fn snap_camera_to_active(&mut self) {
        self.sim.snap_camera_to_active();
    }

    pub fn jump_camera_to_tile(&mut self, tx: i32, ty: i32) {
        self.sim.jump_camera_to_tile(tx, ty);
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        let Some(safe_delta) = sanitize_zoom_delta(delta) else {
            return;
        };
        self.sim.zoom = (self.sim.zoom + safe_delta).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        if !zoom.is_finite() {
            return;
        }
        self.sim.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn select_blockhead(&mut self, index: usize) -> bool {
        self.sim.select_blockhead(index)
    }

    pub fn warp_blockhead(&mut self, name: &str, style_seed: u32) -> Result<usize, JsValue> {
        self.sim
            .warp_blockhead(name.to_owned(), style_seed)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn select_slot(&mut self, slot_index: usize) {
        self.sim.select_slot(slot_index);
    }

    pub fn select_slot_for_place(&mut self, slot_index: usize) -> bool {
        self.sim.select_slot_for_place(slot_index)
    }

    pub fn select_item(&mut self, item_id: &str) {
        self.sim.select_item_by_str(item_id);
    }

    pub fn equip_slot(&mut self, slot_index: usize) -> Result<(), JsValue> {
        self.sim
            .equip_slot(slot_index)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn unequip_slot(&mut self, slot_name: &str) -> Result<(), JsValue> {
        let slot = parse_equip_slot(slot_name)?;
        self.sim
            .unequip_slot(slot)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn open_station_at(&mut self, tx: i32, ty: i32) -> Result<String, JsValue> {
        self.sim
            .select_active_station(TilePos::new(tx, ty))
            .map(|kind| kind.id_str().to_owned())
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn close_station(&mut self) {
        self.sim.close_station_active();
    }

    pub fn craft(&mut self, recipe_id: &str) -> bool {
        self.sim.craft(recipe_id).is_ok()
    }

    pub fn craft_detailed(&mut self, recipe_id: &str) -> Result<String, JsValue> {
        let outcome = self
            .sim
            .craft(recipe_id)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        serde_json::to_string(&outcome).map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn finish_craft_with_tc(&mut self) -> Result<String, JsValue> {
        let outcome = self
            .sim
            .finish_craft_with_tc()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        serde_json::to_string(&outcome).map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn stoke_active_station(&mut self, item_id: &str, qty: u32) -> Result<f32, JsValue> {
        let item = parse_item_id(item_id)?;
        self.sim
            .stoke_active_station(item, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn upgrade_active_station(&mut self) -> Result<u8, JsValue> {
        self.sim
            .upgrade_active_station()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn teleport_to_portal(&mut self, tx: i32, ty: i32) -> Result<(), JsValue> {
        self.sim
            .teleport_active_to_portal(TilePos::new(tx, ty))
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn chest_transfer(
        &mut self,
        slot_index: usize,
        to_chest: bool,
        qty: u32,
    ) -> Result<(), JsValue> {
        self.sim
            .chest_transfer(slot_index, to_chest, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn trade_buy(&mut self, item_id: &str, qty: u32) -> Result<u32, JsValue> {
        let item = parse_item_id(item_id)?;
        self.sim
            .trade_buy(item, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn trade_sell(&mut self, item_id: &str, qty: u32) -> Result<u32, JsValue> {
        let item = parse_item_id(item_id)?;
        self.sim
            .trade_sell(item, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn exchange_coins(&mut self, mode: &str, qty: u32) -> Result<f64, JsValue> {
        let parsed = parse_coin_exchange_mode(mode)?;
        self.sim
            .exchange_coins(parsed, qty)
            .map(|amount| amount as f64)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn toggle_door_at(&mut self, tx: i32, ty: i32) -> bool {
        self.sim.toggle_door_at(TilePos::new(tx, ty))
    }

    pub fn toggle_door_canvas(&mut self, norm_x: f32, norm_y: f32) -> bool {
        let Some(nx) = sanitize_norm(norm_x) else {
            return false;
        };
        let Some(ny) = sanitize_norm(norm_y) else {
            return false;
        };
        let (tx, ty) = self.renderer.screen_to_world(&self.sim, nx, ny);
        self.toggle_door_at(tx, ty)
    }

    pub fn load_steam_generator(
        &mut self,
        tx: i32,
        ty: i32,
        item_id: &str,
        qty: u32,
    ) -> Result<u32, JsValue> {
        let item = parse_item_id(item_id)?;
        self.sim
            .load_steam_generator(TilePos::new(tx, ty), item, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn meditate_active(&mut self) {
        self.sim.meditate_active();
    }

    pub fn sleep_now(&mut self) {
        self.sim.sleep_active();
    }

    pub fn sleep_active(&mut self) {
        self.sim.sleep_active();
    }

    pub fn toggle_jetpack_flight(&mut self) -> bool {
        self.sim.toggle_jetpack_flight()
    }

    pub fn try_toggle_jetpack_flight(&mut self) -> Result<bool, JsValue> {
        self.sim
            .try_toggle_jetpack_flight()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn refuel_jetpack(&mut self) -> Result<f32, JsValue> {
        self.sim
            .refuel_jetpack()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn board_or_exit_vehicle(&mut self) -> bool {
        self.sim.board_or_exit_vehicle()
    }

    pub fn try_board_or_exit_vehicle(&mut self) -> Result<String, JsValue> {
        let action = self
            .sim
            .try_board_or_exit_vehicle()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let label = match action {
            VehicleAction::Boarded { .. } => "boarded",
            VehicleAction::Exited { .. } => "exited",
        };
        Ok(label.to_owned())
    }

    pub fn couple_train_car(&mut self, vehicle_id: u32, item_id: &str) -> Result<(), JsValue> {
        let item = parse_item_id(item_id)?;
        self.sim
            .couple_train_car(VehicleId(vehicle_id), item)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn refuel_vehicle(
        &mut self,
        vehicle_id: u32,
        item_id: &str,
        qty: u32,
    ) -> Result<f32, JsValue> {
        let item = parse_item_id(item_id)?;
        self.sim
            .refuel_vehicle(VehicleId(vehicle_id), item, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn rename_train_station(&mut self, tx: i32, ty: i32, name: &str) -> Result<(), JsValue> {
        self.sim
            .rename_train_station(TilePos::new(tx, ty), name.to_owned())
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn dispatch_train_to_station(&mut self, tx: i32, ty: i32) -> Result<(), JsValue> {
        self.sim
            .dispatch_train_to_station(TilePos::new(tx, ty))
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn train_cargo_transfer(
        &mut self,
        vehicle_id: u32,
        slot_index: usize,
        to_train: bool,
        qty: u32,
    ) -> Result<(), JsValue> {
        self.sim
            .train_cargo_transfer(VehicleId(vehicle_id), slot_index, to_train, qty)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn clear_queue(&mut self) {
        self.sim.clear_queue_active();
    }

    pub fn new_world(
        &mut self,
        seed: u32,
        custom_rules_json: Option<String>,
    ) -> Result<(), JsValue> {
        let rules = parse_custom_rules(custom_rules_json.as_deref())?;
        self.sim = Simulation::new(seed, rules);
        Ok(())
    }

    pub fn load_save_json(&mut self, saved_json: &str) -> Result<(), JsValue> {
        let loaded = Simulation::from_save_json(saved_json)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        self.sim = loaded;
        Ok(())
    }

    pub fn apply_custom_rules(&mut self, custom_rules_json: &str) -> Result<(), JsValue> {
        let rules = parse_custom_rules(Some(custom_rules_json))?;
        self.sim.apply_custom_rules(rules);
        Ok(())
    }

    pub fn custom_rules_json(&self) -> String {
        serde_json::to_string(self.sim.rules()).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn hud_json(&self) -> String {
        serde_json::to_string(&self.sim.hud_snapshot()).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn station_json(&self) -> String {
        serde_json::to_string(&self.sim.station_snapshot()).unwrap_or_else(|_| "null".to_owned())
    }

    pub fn chest_json(&self) -> String {
        serde_json::to_string(&self.sim.chest_snapshot()).unwrap_or_else(|_| "null".to_owned())
    }

    pub fn trade_json(&self) -> String {
        serde_json::to_string(&self.sim.trade_snapshot()).unwrap_or_else(|_| "null".to_owned())
    }

    pub fn minimap_bytes(&self) -> Vec<u8> {
        self.sim.minimap_bytes()
    }

    pub fn take_sounds_json(&mut self) -> String {
        let cues = self.sim.take_sounds();
        serde_json::to_string(&cues).unwrap_or_else(|_| "[]".to_owned())
    }

    pub fn take_events_json(&mut self) -> String {
        let events = self.sim.take_events();
        serde_json::to_string(&events).unwrap_or_else(|_| "[]".to_owned())
    }

    pub fn save_json(&self) -> String {
        self.sim.to_save_json()
    }
}

fn sanitize_dt(dt: f32) -> f32 {
    if dt.is_finite() && dt > 0.0 {
        dt.min(0.05)
    } else {
        0.0
    }
}

fn sanitize_axis(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn sanitize_norm(v: f32) -> Option<f32> {
    v.is_finite().then(|| v.clamp(0.0, 1.0))
}

fn sanitize_pan(v: f32, limit: f32) -> Option<f32> {
    v.is_finite().then(|| v.clamp(-limit, limit))
}

fn sanitize_zoom_delta(delta: f32) -> Option<f32> {
    delta.is_finite().then(|| delta.clamp(-1.25, 1.25))
}

fn parse_item_id(raw: &str) -> Result<ItemId, JsValue> {
    ItemId::from_id_str(raw).ok_or_else(|| JsValue::from_str("unknown item id"))
}

fn parse_equip_slot(raw: &str) -> Result<EquipSlot, JsValue> {
    match raw {
        "head" => Ok(EquipSlot::Head),
        "torso" => Ok(EquipSlot::Torso),
        "legs" => Ok(EquipSlot::Legs),
        "feet" => Ok(EquipSlot::Feet),
        _ => Err(JsValue::from_str("unknown equipment slot")),
    }
}

fn parse_coin_exchange_mode(raw: &str) -> Result<CoinExchangeMode, JsValue> {
    let quoted = serde_json::to_string(raw).map_err(|err| JsValue::from_str(&err.to_string()))?;
    serde_json::from_str::<CoinExchangeMode>(&quoted)
        .map_err(|_| JsValue::from_str("unknown coin exchange mode"))
}

fn parse_custom_rules(raw: Option<&str>) -> Result<CustomRules, JsValue> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(CustomRules::standard());
    };
    let mut rules = serde_json::from_str::<CustomRules>(text)
        .map_err(|err| JsValue::from_str(&format!("invalid custom rules json: {err}")))?;
    rules.enforce_latch();
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizers_guard_against_nan_inf_and_out_of_range() {
        assert_eq!(sanitize_dt(f32::NAN), 0.0);
        assert_eq!(sanitize_dt(f32::INFINITY), 0.0);
        assert_eq!(sanitize_dt(-0.5), 0.0);
        assert_eq!(sanitize_dt(0.5), 0.05);
        assert_eq!(sanitize_dt(0.016), 0.016);

        assert_eq!(sanitize_axis(f32::NAN), 0.0);
        assert_eq!(sanitize_axis(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_axis(4.0), 1.0);
        assert_eq!(sanitize_axis(-4.0), -1.0);

        assert_eq!(sanitize_norm(f32::NAN), None);
        assert_eq!(sanitize_norm(f32::INFINITY), None);
        assert_eq!(sanitize_norm(-0.2), Some(0.0));
        assert_eq!(sanitize_norm(1.5), Some(1.0));

        assert_eq!(sanitize_pan(f32::NAN, MAX_PAN_TILES), None);
        assert_eq!(sanitize_pan(500.0, MAX_PAN_TILES), Some(MAX_PAN_TILES));
        assert_eq!(sanitize_zoom_delta(f32::INFINITY), None);
        assert_eq!(sanitize_zoom_delta(5.0), Some(1.25));
    }
}
