use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::entities::Inventory;
use crate::ids::{ItemId, TilePos};

pub const COPPER_PER_GOLD: u64 = 100;
pub const GOLD_PER_PLATINUM: u64 = 100;
pub const COPPER_PER_PLATINUM: u64 = 10_000;

pub const MIN_PRICE_MULT: f32 = 0.40;
pub const MAX_PRICE_MULT: f32 = 4.00;
pub const BUY_DRIFT_PER_UNIT: f32 = 1.03;
pub const SELL_DRIFT_PER_UNIT: f32 = 0.97;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CoinBreakdown {
    pub platinum: u64,
    pub gold: u64,
    pub copper: u64,
}

impl CoinBreakdown {
    pub const fn from_copper(total: u64) -> Self {
        let platinum = total / COPPER_PER_PLATINUM;
        let rem = total % COPPER_PER_PLATINUM;
        let gold = rem / COPPER_PER_GOLD;
        let copper = rem % COPPER_PER_GOLD;
        Self {
            platinum,
            gold,
            copper,
        }
    }

    pub const fn total_copper(self) -> u64 {
        self.platinum
            .saturating_mul(COPPER_PER_PLATINUM)
            .saturating_add(self.gold.saturating_mul(COPPER_PER_GOLD))
            .saturating_add(self.copper)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoinExchangeMode {
    CopperToGold,
    GoldToCopper,
    GoldToPlatinum,
    PlatinumToGold,
    CopperIngotToCoins,
    GoldIngotToCoins,
    PlatinumIngotToCoins,
    DepositInventoryCoins,
    WithdrawCopper,
    WithdrawGold,
    WithdrawPlatinum,
}

/// Exact v1.6.x Trade Portal sell price invariant: `floor(current_buy_price * 0.25).max(1)`.
pub const fn sell_price_for_buy(current_buy_copper: u64) -> u64 {
    let quarter = current_buy_copper / 4;
    if quarter == 0 { 1 } else { quarter }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TradeCatalogEntry {
    pub item: ItemId,
    pub min_portal_level: u8,
    pub base_buy_copper: u64,
}

const fn entry(item: ItemId, min_portal_level: u8, base_buy_copper: u64) -> TradeCatalogEntry {
    TradeCatalogEntry {
        item,
        min_portal_level,
        base_buy_copper,
    }
}

pub const TRADE_CATALOG: &[TradeCatalogEntry] = &[
    // Lv1: Terrain, wood, food, basic supplies
    entry(ItemId::Dirt, 1, 4),
    entry(ItemId::Sand, 1, 10),
    entry(ItemId::Stone, 1, 12),
    entry(ItemId::Wood, 1, 20),
    entry(ItemId::Stick, 1, 4),
    entry(ItemId::Plank, 1, 10),
    entry(ItemId::Apple, 1, 12),
    entry(ItemId::Carrot, 1, 10),
    entry(ItemId::Coal, 1, 20),
    entry(ItemId::Torch, 1, 4),
    entry(ItemId::Flint, 1, 12),
    entry(ItemId::Flax, 1, 12),
    // Lv2: Early ores, ingots, textiles, early tools
    entry(ItemId::Clay, 2, 8),
    entry(ItemId::Gravel, 2, 8),
    entry(ItemId::CopperOre, 2, 35),
    entry(ItemId::CopperIngot, 2, 64),
    entry(ItemId::TinOre, 2, 35),
    entry(ItemId::TinIngot, 2, 64),
    entry(ItemId::BronzeIngot, 2, 100),
    entry(ItemId::Glass, 2, 12),
    entry(ItemId::Linen, 2, 24),
    entry(ItemId::Leather, 2, 48),
    entry(ItemId::Fur, 2, 56),
    entry(ItemId::StonePickaxe, 2, 40),
    entry(ItemId::CopperPickaxe, 2, 180),
    // Lv3: Mid-tier metals, armor, furniture
    entry(ItemId::IronOre, 3, 64),
    entry(ItemId::IronIngot, 3, 140),
    entry(ItemId::GoldOre, 3, 160),
    entry(ItemId::GoldIngot, 3, 320),
    entry(ItemId::Marble, 3, 24),
    entry(ItemId::BlackSand, 3, 200),
    entry(ItemId::IronPickaxe, 3, 400),
    entry(ItemId::GoldPickaxe, 3, 1_100),
    entry(ItemId::IronSword, 3, 420),
    entry(ItemId::SoftBed, 3, 350),
    entry(ItemId::WoodChest, 3, 48),
    entry(ItemId::GoldChest, 3, 1_600),
    entry(ItemId::WoodenBoat, 3, 120),
    // Lv4: Steel, electricity, rails, early gems
    entry(ItemId::SteelIngot, 4, 220),
    entry(ItemId::SteelBlock, 4, 1_000),
    entry(ItemId::CopperWire, 4, 10),
    entry(ItemId::Magnet, 4, 340),
    entry(ItemId::SteamEngine, 4, 1_800),
    entry(ItemId::ElectricMotor, 4, 1_600),
    entry(ItemId::Rail, 4, 24),
    entry(ItemId::Amethyst, 4, 600),
    entry(ItemId::Sapphire, 4, 1_200),
    entry(ItemId::Emerald, 4, 2_400),
    entry(ItemId::IceHelmet, 4, 520),
    entry(ItemId::IceChestplate, 4, 680),
    // Lv5: Oil, fuel, carbon fiber, titanium
    entry(ItemId::Oil, 5, 80),
    entry(ItemId::Fuel, 5, 900),
    entry(ItemId::Epoxy, 5, 650),
    entry(ItemId::CarbonFiber, 5, 1_400),
    entry(ItemId::CarbonFiberSheet, 5, 3_000),
    entry(ItemId::SiliconIngot, 5, 300),
    entry(ItemId::SiliconWafer, 5, 160),
    entry(ItemId::TitaniumOre, 5, 360),
    entry(ItemId::TitaniumIngot, 5, 900),
    entry(ItemId::Ruby, 5, 4_800),
    entry(ItemId::SolarPanel, 5, 800),
    entry(ItemId::Flywheel, 5, 2_000),
    entry(ItemId::SteamGenerator, 5, 3_000),
    // Lv6: Platinum, diamond, jetpack components, elite gear
    entry(ItemId::PlatinumOre, 6, 14_000),
    entry(ItemId::PlatinumIngot, 6, 28_000),
    entry(ItemId::Diamond, 6, 9_600),
    entry(ItemId::DiamondPickaxe, 6, 28_000),
    entry(ItemId::TitaniumPickaxe, 6, 3_400),
    entry(ItemId::TitaniumSword, 6, 3_400),
    entry(ItemId::CarbonFiberWing, 6, 11_000),
    entry(ItemId::JetpackChassis, 6, 12_000),
    entry(ItemId::JetEngine, 6, 5_600),
    entry(ItemId::Jetpack, 6, 48_000),
    entry(ItemId::GoldenBed, 6, 24_000),
];

pub fn find_catalog_entry(item: ItemId) -> Option<&'static TradeCatalogEntry> {
    TRADE_CATALOG.iter().find(|e| e.item == item)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TradePortalMarket {
    pub price_multipliers: BTreeMap<ItemId, f32>,
}

impl TradePortalMarket {
    pub fn multiplier_for(&self, item: ItemId) -> f32 {
        self.price_multipliers
            .get(&item)
            .copied()
            .unwrap_or(1.0)
            .clamp(MIN_PRICE_MULT, MAX_PRICE_MULT)
    }

    pub fn current_buy_copper(&self, item: ItemId, free_trade: bool) -> Option<u64> {
        let entry = find_catalog_entry(item)?;
        if free_trade {
            return Some(0);
        }
        let mult = self.multiplier_for(item);
        Some(((entry.base_buy_copper as f64 * mult as f64).round() as u64).max(1))
    }

    pub fn current_sell_copper(&self, item: ItemId) -> Option<u64> {
        let buy = self.current_buy_copper(item, false)?;
        Some(sell_price_for_buy(buy))
    }

    pub fn apply_buy_drift(&mut self, item: ItemId, qty: u32) -> u64 {
        let Some(entry) = find_catalog_entry(item) else {
            return 0;
        };
        let mut mult = self.multiplier_for(item);
        let mut total = 0_u64;
        for _ in 0..qty {
            let unit = ((entry.base_buy_copper as f64 * mult as f64).round() as u64).max(1);
            total = total.saturating_add(unit);
            mult = (mult * BUY_DRIFT_PER_UNIT).clamp(MIN_PRICE_MULT, MAX_PRICE_MULT);
        }
        self.price_multipliers.insert(item, mult);
        total
    }

    pub fn quote_buy_copper(&self, item: ItemId, qty: u32, free_trade: bool) -> Option<u64> {
        let entry = find_catalog_entry(item)?;
        if free_trade {
            return Some(0);
        }
        let mut mult = self.multiplier_for(item);
        let mut total = 0_u64;
        for _ in 0..qty {
            let unit = ((entry.base_buy_copper as f64 * mult as f64).round() as u64).max(1);
            total = total.saturating_add(unit);
            mult = (mult * BUY_DRIFT_PER_UNIT).clamp(MIN_PRICE_MULT, MAX_PRICE_MULT);
        }
        Some(total)
    }

    pub fn apply_sell_drift(&mut self, item: ItemId, qty: u32) -> u64 {
        let Some(entry) = find_catalog_entry(item) else {
            return 0;
        };
        let mut mult = self.multiplier_for(item);
        let mut total = 0_u64;
        for _ in 0..qty {
            let buy = ((entry.base_buy_copper as f64 * mult as f64).round() as u64).max(1);
            total = total.saturating_add(sell_price_for_buy(buy));
            mult = (mult * SELL_DRIFT_PER_UNIT).clamp(MIN_PRICE_MULT, MAX_PRICE_MULT);
        }
        self.price_multipliers.insert(item, mult);
        total
    }

    pub fn mean_revert_day(&mut self) {
        for mult in self.price_multipliers.values_mut() {
            *mult = (*mult + (1.0 - *mult) * 0.10).clamp(MIN_PRICE_MULT, MAX_PRICE_MULT);
        }
        self.price_multipliers
            .retain(|_, mult| (*mult - 1.0).abs() > 1e-3);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TradeEconomy {
    pub wallet_copper: u64,
    pub portals: BTreeMap<TilePos, TradePortalMarket>,
}

impl TradeEconomy {
    pub fn portal_market(&self, pos: TilePos) -> Option<&TradePortalMarket> {
        self.portals.get(&pos)
    }

    pub fn portal_market_mut(&mut self, pos: TilePos) -> &mut TradePortalMarket {
        self.portals.entry(pos).or_default()
    }

    pub fn inventory_coin_copper(inv: &Inventory) -> u64 {
        let copper = inv.count(ItemId::CopperCoin) as u64;
        let gold = (inv.count(ItemId::GoldCoin) as u64).saturating_mul(COPPER_PER_GOLD);
        let plat = (inv.count(ItemId::PlatinumCoin) as u64).saturating_mul(COPPER_PER_PLATINUM);
        copper.saturating_add(gold).saturating_add(plat)
    }

    pub fn total_liquidity_copper(&self, inv: &Inventory) -> u64 {
        self.wallet_copper
            .saturating_add(Self::inventory_coin_copper(inv))
    }

    pub fn deposit_inventory_coins(&mut self, inv: &mut Inventory) -> u64 {
        let total = Self::inventory_coin_copper(inv);
        if total == 0 {
            return 0;
        }
        let c = inv.count(ItemId::CopperCoin);
        let g = inv.count(ItemId::GoldCoin);
        let p = inv.count(ItemId::PlatinumCoin);
        if c > 0 {
            inv.consume_item(ItemId::CopperCoin, c);
        }
        if g > 0 {
            inv.consume_item(ItemId::GoldCoin, g);
        }
        if p > 0 {
            inv.consume_item(ItemId::PlatinumCoin, p);
        }
        self.wallet_copper = self.wallet_copper.saturating_add(total);
        total
    }

    /// Deducts `cost_copper` from wallet first, then draws from inventory coins (depositing any
    /// leftover change back into `wallet_copper`). Atomic: never mutates on insufficient funds.
    pub fn spend_copper(&mut self, inv: &mut Inventory, cost_copper: u64) -> Result<(), TradeError> {
        let avail = self.total_liquidity_copper(inv);
        if avail < cost_copper {
            return Err(TradeError::InsufficientFunds {
                required_copper: cost_copper,
                have_copper: avail,
            });
        }
        if self.wallet_copper >= cost_copper {
            self.wallet_copper -= cost_copper;
            return Ok(());
        }
        self.deposit_inventory_coins(inv);
        self.wallet_copper = self.wallet_copper.saturating_sub(cost_copper);
        Ok(())
    }

    pub fn credit_copper(&mut self, amount: u64) {
        self.wallet_copper = self.wallet_copper.saturating_add(amount);
    }

    pub fn mean_revert_day(&mut self) {
        for market in self.portals.values_mut() {
            market.mean_revert_day();
        }
    }

    pub fn snapshot(
        &self,
        pos: TilePos,
        level: u8,
        free_trade: bool,
        inv: &Inventory,
    ) -> TradeSnapshot {
        let empty = TradePortalMarket::default();
        let market = self.portals.get(&pos).unwrap_or(&empty);
        let total_copper = self.total_liquidity_copper(inv);
        let listings = TRADE_CATALOG
            .iter()
            .map(|e| {
                let mult = market.multiplier_for(e.item);
                let buy_copper = if free_trade {
                    0
                } else {
                    ((e.base_buy_copper as f64 * mult as f64).round() as u64).max(1)
                };
                let market_buy = ((e.base_buy_copper as f64 * mult as f64).round() as u64).max(1);
                let sell_copper = sell_price_for_buy(market_buy);
                TradeListingView {
                    item: e.item,
                    min_portal_level: e.min_portal_level,
                    unlocked: level >= e.min_portal_level,
                    buy_copper,
                    sell_copper,
                    price_multiplier: mult,
                    owned_qty: inv.count(e.item),
                }
            })
            .collect();
        TradeSnapshot {
            pos,
            level,
            max_level: crate::ids::StationKind::TradePortal.max_level(),
            free_trade,
            wallet: CoinBreakdown::from_copper(total_copper),
            total_copper,
            listings,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeListingView {
    pub item: ItemId,
    pub min_portal_level: u8,
    pub unlocked: bool,
    pub buy_copper: u64,
    pub sell_copper: u64,
    pub price_multiplier: f32,
    pub owned_qty: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeSnapshot {
    pub pos: TilePos,
    pub level: u8,
    pub max_level: u8,
    pub free_trade: bool,
    pub wallet: CoinBreakdown,
    pub total_copper: u64,
    pub listings: Vec<TradeListingView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TradeError {
    NoActiveTradePortal,
    PortalOutOfRange,
    ItemNotTradable(ItemId),
    PortalLevelTooLow {
        required: u8,
        current: u8,
    },
    ZeroQuantity,
    InsufficientFunds {
        required_copper: u64,
        have_copper: u64,
    },
    InsufficientItems {
        item: ItemId,
        required: u32,
        have: u32,
    },
    InventoryFull,
    BlockheadUnavailable,
}

impl fmt::Display for TradeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveTradePortal => write!(f, "no active trade portal is open"),
            Self::PortalOutOfRange => write!(f, "trade portal is out of reach"),
            Self::ItemNotTradable(item) => write!(f, "{item:?} cannot be traded"),
            Self::PortalLevelTooLow { required, current } => {
                write!(f, "trade portal level {current} is below required level {required}")
            }
            Self::ZeroQuantity => write!(f, "trade quantity must be at least 1"),
            Self::InsufficientFunds {
                required_copper,
                have_copper,
            } => write!(f, "need {required_copper} copper coins, have {have_copper}"),
            Self::InsufficientItems {
                item,
                required,
                have,
            } => write!(f, "need {required} of {item:?}, have {have}"),
            Self::InventoryFull => write!(f, "inventory is full"),
            Self::BlockheadUnavailable => write!(f, "blockhead cannot trade right now"),
        }
    }
}

impl std::error::Error for TradeError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::recipes::RECIPES;

    fn min_buy_at_floor(base_buy_copper: u64) -> u64 {
        ((base_buy_copper as f64 * MIN_PRICE_MULT as f64).round() as u64).max(1)
    }

    #[test]
    fn d1_zero_arbitrage_across_all_recipes_chains_and_coin_minting() {
        // 1. Direct coin-minting bounds at MIN_PRICE_MULT (0.40x)
        let plat_ingot = find_catalog_entry(ItemId::PlatinumIngot).expect("PlatinumIngot");
        let plat_ore = find_catalog_entry(ItemId::PlatinumOre).expect("PlatinumOre");
        let gold_ingot = find_catalog_entry(ItemId::GoldIngot).expect("GoldIngot");
        let gold_ore = find_catalog_entry(ItemId::GoldOre).expect("GoldOre");
        let copper_ingot = find_catalog_entry(ItemId::CopperIngot).expect("CopperIngot");
        let copper_ore = find_catalog_entry(ItemId::CopperOre).expect("CopperOre");

        assert!(min_buy_at_floor(plat_ingot.base_buy_copper) > COPPER_PER_PLATINUM);
        assert!(2 * min_buy_at_floor(plat_ore.base_buy_copper) > COPPER_PER_PLATINUM);
        assert!(min_buy_at_floor(gold_ingot.base_buy_copper) > COPPER_PER_GOLD);
        assert!(2 * min_buy_at_floor(gold_ore.base_buy_copper) > COPPER_PER_GOLD);
        assert!(min_buy_at_floor(copper_ingot.base_buy_copper) > 20);
        assert!(2 * min_buy_at_floor(copper_ore.base_buy_copper) > 20);

        // 2. Single-step check on EVERY non-sluice recipe whose inputs and output are in TRADE_CATALOG
        for recipe in RECIPES {
            if recipe.is_sluice || recipe.tc_cost > 0 {
                continue;
            }
            let Some(out_entry) = find_catalog_entry(recipe.output) else {
                continue;
            };
            let mut all_in_catalog = true;
            let mut min_input_sum = 0_u64;
            let mut base_input_sum = 0_u64;
            for ing in recipe.inputs {
                if let Some(in_entry) = find_catalog_entry(ing.item) {
                    min_input_sum += ing.qty as u64 * min_buy_at_floor(in_entry.base_buy_copper);
                    base_input_sum += ing.qty as u64 * in_entry.base_buy_copper;
                } else {
                    all_in_catalog = false;
                    break;
                }
            }
            if !all_in_catalog {
                continue;
            }
            let base_sell_total =
                recipe.output_qty as u64 * sell_price_for_buy(out_entry.base_buy_copper);
            assert!(
                min_input_sum > base_sell_total,
                "arbitrage at 0.40x input -> 1.0x output for recipe {}: min_in={min_input_sum} <= sell={base_sell_total}",
                recipe.id
            );
            assert!(
                base_input_sum > base_sell_total,
                "arbitrage at 1.0x for recipe {}: base_in={base_input_sum} <= sell={base_sell_total}",
                recipe.id
            );
        }

        // 3. Full multi-step Bellman-Ford relaxation over TRADE_CATALOG (at 0.40x) + all RECIPES (tc_cost == 0, !is_sluice)
        let mut min_unit_cost: BTreeMap<ItemId, f64> = BTreeMap::new();
        for entry in TRADE_CATALOG {
            min_unit_cost.insert(entry.item, min_buy_at_floor(entry.base_buy_copper) as f64);
        }
        for _ in 0..16 {
            let mut changed = false;
            for recipe in RECIPES {
                if recipe.is_sluice || recipe.tc_cost > 0 || recipe.output_qty == 0 {
                    continue;
                }
                let mut total_in = 0.0_f64;
                let mut ok = true;
                for ing in recipe.inputs {
                    if let Some(&c) = min_unit_cost.get(&ing.item) {
                        total_in += c * ing.qty as f64;
                    } else {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    continue;
                }
                let per_out = total_in / recipe.output_qty as f64;
                let cur = min_unit_cost
                    .get(&recipe.output)
                    .copied()
                    .unwrap_or(f64::INFINITY);
                if per_out + 1e-6 < cur {
                    min_unit_cost.insert(recipe.output, per_out);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // No multi-step craft/smelt chain can undercut any catalog item's 1.0x sell price or coin face value!
        for entry in TRADE_CATALOG {
            let min_cost = min_unit_cost[&entry.item];
            let sell_1x = sell_price_for_buy(entry.base_buy_copper) as f64;
            assert!(
                min_cost > sell_1x,
                "multi-step arbitrage for {:?}: min_cost={min_cost:.2} <= sell_1x={sell_1x:.2}",
                entry.item
            );
        }
        assert!(min_unit_cost[&ItemId::CopperCoin] > 1.0);
        assert!(min_unit_cost[&ItemId::GoldCoin] > COPPER_PER_GOLD as f64);
        assert!(min_unit_cost[&ItemId::PlatinumCoin] > COPPER_PER_PLATINUM as f64);
    }
}
