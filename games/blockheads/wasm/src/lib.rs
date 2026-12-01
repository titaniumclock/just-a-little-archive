mod atlas;
mod renderer;

use game_blockheads_core::sim::Simulation;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::renderer::WgpuRenderer;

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
    ) -> Result<BlockheadsEngine, JsValue> {
        let renderer = WgpuRenderer::new(canvas, width, height)
            .await
            .map_err(|err| JsValue::from_str(&err))?;

        let sim = saved_json
            .as_deref()
            .and_then(|raw| Simulation::from_save_json(raw).ok())
            .unwrap_or_else(|| Simulation::new(seed));

        Ok(Self { sim, renderer })
    }

    pub fn backend_name(&self) -> String {
        self.renderer.backend_name().to_owned()
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    pub fn step_and_render(&mut self, dt: f32, manual_dx: f32, manual_dy: f32, manual_jump: bool) {
        self.sim.step(dt, manual_dx, manual_dy, manual_jump);
        self.renderer.render(&self.sim);
    }

    pub fn tap_canvas(&mut self, norm_x: f32, norm_y: f32, place_mode: bool) {
        let (tx, ty) = self.renderer.screen_to_world(&self.sim, norm_x, norm_y);
        self.sim.tap_tile(tx, ty, place_mode);
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.sim.zoom = (self.sim.zoom + delta).clamp(0.68, 1.80);
    }

    pub fn select_item(&mut self, item_id: &str) {
        self.sim.select_item(item_id);
    }

    pub fn craft(&mut self, recipe_id: &str) -> bool {
        self.sim.craft(recipe_id)
    }

    pub fn clear_queue(&mut self) {
        self.sim.clear_queue();
    }

    pub fn close_station(&mut self) {
        self.sim.close_station();
    }

    pub fn sleep_now(&mut self) {
        self.sim.sleep_now();
    }

    pub fn new_world(&mut self, seed: u32) {
        self.sim = Simulation::new(seed);
    }

    pub fn hud_json(&self) -> String {
        serde_json::to_string(&self.sim.hud_snapshot()).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn take_sounds_json(&mut self) -> String {
        let cues = self.sim.take_sound_cues();
        serde_json::to_string(&cues).unwrap_or_else(|_| "[]".to_owned())
    }

    pub fn save_json(&self) -> String {
        self.sim.to_save_json().unwrap_or_default()
    }
}
