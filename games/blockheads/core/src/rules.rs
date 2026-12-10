use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldDimensions {
    pub width: usize,
    pub height: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldSize {
    Quarter,
    Half,
    #[default]
    Standard,
    Large,
}

impl WorldSize {
    pub const ALL: [Self; 4] = [Self::Quarter, Self::Half, Self::Standard, Self::Large];

    pub const fn dimensions(self) -> WorldDimensions {
        match self {
            Self::Quarter => WorldDimensions {
                width: 192,
                height: 128,
            },
            Self::Half => WorldDimensions {
                width: 256,
                height: 144,
            },
            Self::Standard => WorldDimensions {
                width: 384,
                height: 160,
            },
            Self::Large => WorldDimensions {
                width: 512,
                height: 192,
            },
        }
    }

    pub const fn width(self) -> usize {
        self.dimensions().width
    }

    pub const fn height(self) -> usize {
        self.dimensions().height
    }

    pub const fn space_altitude_y(self) -> i32 {
        match self {
            Self::Quarter => 14,
            Self::Half => 16,
            Self::Standard => 18,
            Self::Large => 22,
        }
    }

    pub const fn sky_island_floor_y(self) -> i32 {
        match self {
            Self::Quarter => 38,
            Self::Half => 42,
            Self::Standard => 46,
            Self::Large => 54,
        }
    }

    pub const fn surface_base_y(self) -> i32 {
        match self {
            Self::Quarter => 54,
            Self::Half => 60,
            Self::Standard => 66,
            Self::Large => 76,
        }
    }

    pub const fn sea_level_y(self) -> i32 {
        match self {
            Self::Quarter => 58,
            Self::Half => 64,
            Self::Standard => 70,
            Self::Large => 81,
        }
    }

    pub fn from_dimensions(width: usize, height: usize) -> Option<Self> {
        let target = WorldDimensions { width, height };
        Self::ALL
            .into_iter()
            .find(|preset| preset.dimensions() == target)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClimateSetting {
    Dry,
    #[default]
    Normal,
    Wet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemperatureSetting {
    Frozen,
    Cold,
    #[default]
    Normal,
    Warm,
    Hot,
}

impl TemperatureSetting {
    pub const fn offset_c(self) -> f32 {
        match self {
            Self::Frozen => -18.0,
            Self::Cold => -9.0,
            Self::Normal => 0.0,
            Self::Warm => 9.0,
            Self::Hot => 18.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OceanSetting {
    None,
    Shallow,
    #[default]
    Normal,
    Deep,
}

impl OceanSetting {
    pub const fn max_depth(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Shallow => 5,
            Self::Normal => 11,
            Self::Deep => 17,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DensitySetting {
    None,
    Sparse,
    #[default]
    Normal,
    Abundant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthMode {
    #[default]
    Normal,
    Hard,
    Invincible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatDrainMode {
    #[default]
    Normal,
    Slow,
    None,
}

impl StatDrainMode {
    pub const fn drain_scale(self) -> f32 {
        match self {
            Self::Normal => 1.0,
            Self::Slow => 0.5,
            Self::None => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeSpeedPreset {
    Half,
    #[default]
    Normal,
    Double,
    Quad,
}

impl TimeSpeedPreset {
    pub const fn multiplier(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::Normal => 1.0,
            Self::Double => 2.0,
            Self::Quad => 4.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveRulesPatch {
    pub health_mode: HealthMode,
    pub hunger_mode: StatDrainMode,
    pub happiness_mode: StatDrainMode,
    pub energy_mode: StatDrainMode,
    pub environment_mode: StatDrainMode,
    pub peaceful_creatures: bool,
    pub time_speed: TimeSpeedPreset,
    pub free_trade: bool,
}

/// Custom Rules configuration (v1.6.1-v1.6.3) with an irreversible ranked-lock latch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomRules {
    pub world_size: WorldSize,
    pub rainfall: ClimateSetting,
    pub temperature: TemperatureSetting,
    pub oceans: OceanSetting,
    pub plants: DensitySetting,
    pub trees: DensitySetting,
    pub caves: DensitySetting,
    pub sky_islands: DensitySetting,
    pub treasure: DensitySetting,
    pub health_mode: HealthMode,
    pub hunger_mode: StatDrainMode,
    pub happiness_mode: StatDrainMode,
    pub energy_mode: StatDrainMode,
    pub environment_mode: StatDrainMode,
    pub peaceful_creatures: bool,
    pub time_speed: TimeSpeedPreset,
    pub free_trade: bool,
    custom_rules_enabled: bool,
}

impl Default for CustomRules {
    fn default() -> Self {
        Self::standard()
    }
}

impl CustomRules {
    pub const fn standard() -> Self {
        Self {
            world_size: WorldSize::Standard,
            rainfall: ClimateSetting::Normal,
            temperature: TemperatureSetting::Normal,
            oceans: OceanSetting::Normal,
            plants: DensitySetting::Normal,
            trees: DensitySetting::Normal,
            caves: DensitySetting::Normal,
            sky_islands: DensitySetting::Normal,
            treasure: DensitySetting::Normal,
            health_mode: HealthMode::Normal,
            hunger_mode: StatDrainMode::Normal,
            happiness_mode: StatDrainMode::Normal,
            energy_mode: StatDrainMode::Normal,
            environment_mode: StatDrainMode::Normal,
            peaceful_creatures: false,
            time_speed: TimeSpeedPreset::Normal,
            free_trade: false,
            custom_rules_enabled: false,
        }
    }

    pub const fn peaceful() -> Self {
        let mut rules = Self::standard();
        rules.health_mode = HealthMode::Invincible;
        rules.hunger_mode = StatDrainMode::None;
        rules.happiness_mode = StatDrainMode::None;
        rules.energy_mode = StatDrainMode::None;
        rules.environment_mode = StatDrainMode::None;
        rules.peaceful_creatures = true;
        rules.custom_rules_enabled = true;
        rules
    }

    pub const fn desert_world() -> Self {
        let mut rules = Self::standard();
        rules.rainfall = ClimateSetting::Dry;
        rules.temperature = TemperatureSetting::Hot;
        rules.oceans = OceanSetting::None;
        rules.trees = DensitySetting::Sparse;
        rules.custom_rules_enabled = true;
        rules
    }

    pub const fn water_world() -> Self {
        let mut rules = Self::standard();
        rules.rainfall = ClimateSetting::Wet;
        rules.oceans = OceanSetting::Deep;
        rules.custom_rules_enabled = true;
        rules
    }

    pub const fn sky_realm() -> Self {
        let mut rules = Self::standard();
        rules.sky_islands = DensitySetting::Abundant;
        rules.treasure = DensitySetting::Abundant;
        rules.custom_rules_enabled = true;
        rules
    }

    pub const fn matches_standard_settings(&self) -> bool {
        matches!(self.world_size, WorldSize::Standard)
            && matches!(self.rainfall, ClimateSetting::Normal)
            && matches!(self.temperature, TemperatureSetting::Normal)
            && matches!(self.oceans, OceanSetting::Normal)
            && matches!(self.plants, DensitySetting::Normal)
            && matches!(self.trees, DensitySetting::Normal)
            && matches!(self.caves, DensitySetting::Normal)
            && matches!(self.sky_islands, DensitySetting::Normal)
            && matches!(self.treasure, DensitySetting::Normal)
            && matches!(self.health_mode, HealthMode::Normal)
            && matches!(self.hunger_mode, StatDrainMode::Normal)
            && matches!(self.happiness_mode, StatDrainMode::Normal)
            && matches!(self.energy_mode, StatDrainMode::Normal)
            && matches!(self.environment_mode, StatDrainMode::Normal)
            && !self.peaceful_creatures
            && matches!(self.time_speed, TimeSpeedPreset::Normal)
            && !self.free_trade
    }

    pub const fn is_custom(&self) -> bool {
        self.custom_rules_enabled || !self.matches_standard_settings()
    }

    pub fn enable_custom_rules(&mut self) {
        self.custom_rules_enabled = true;
    }

    pub fn enforce_latch(&mut self) {
        if !self.matches_standard_settings() {
            self.custom_rules_enabled = true;
        }
    }

    pub fn apply_in_world_change<F>(&mut self, update: F)
    where
        F: FnOnce(&mut LiveRulesPatch),
    {
        let mut patch = LiveRulesPatch {
            health_mode: self.health_mode,
            hunger_mode: self.hunger_mode,
            happiness_mode: self.happiness_mode,
            energy_mode: self.energy_mode,
            environment_mode: self.environment_mode,
            peaceful_creatures: self.peaceful_creatures,
            time_speed: self.time_speed,
            free_trade: self.free_trade,
        };
        update(&mut patch);
        self.health_mode = patch.health_mode;
        self.hunger_mode = patch.hunger_mode;
        self.happiness_mode = patch.happiness_mode;
        self.energy_mode = patch.energy_mode;
        self.environment_mode = patch.environment_mode;
        self.peaceful_creatures = patch.peaceful_creatures;
        self.time_speed = patch.time_speed;
        self.free_trade = patch.free_trade;
        self.custom_rules_enabled = true;
    }

    pub const fn infinite_health(&self) -> bool {
        matches!(self.health_mode, HealthMode::Invincible)
    }

    pub const fn no_hunger(&self) -> bool {
        matches!(self.hunger_mode, StatDrainMode::None)
    }

    pub const fn always_happy(&self) -> bool {
        matches!(self.happiness_mode, StatDrainMode::None)
    }

    pub const fn no_energy_drain(&self) -> bool {
        matches!(self.energy_mode, StatDrainMode::None)
    }

    pub const fn benign_environment(&self) -> bool {
        matches!(self.environment_mode, StatDrainMode::None)
    }

    pub const fn damage_multiplier(&self) -> f32 {
        match self.health_mode {
            HealthMode::Normal => 1.0,
            HealthMode::Hard => 1.5,
            HealthMode::Invincible => 0.0,
        }
    }

    pub const fn time_speed_multiplier(&self) -> f32 {
        self.time_speed.multiplier()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_rules_latch_is_irreversible_even_after_restoring_standard_values() {
        let mut rules = CustomRules::standard();
        assert!(!rules.is_custom());

        rules.apply_in_world_change(|patch| {
            patch.free_trade = true;
        });
        assert!(rules.is_custom());

        rules.apply_in_world_change(|patch| {
            patch.free_trade = false;
        });
        assert!(rules.matches_standard_settings());
        assert!(rules.is_custom());
    }

    #[test]
    fn enforce_latch_blocks_tampered_save_json() {
        let tampered = r#"{"free_trade":true,"custom_rules_enabled":false}"#;
        let mut parsed: CustomRules = serde_json::from_str(tampered).expect("parse custom rules");
        assert!(parsed.is_custom());
        parsed.enforce_latch();
        assert!(parsed.is_custom());
    }
}
