import {
  fetchJson,
  readStorage,
  renderArcadeBoard,
  writeStorage,
} from '/shared/archive.js';
import initWasm, { BlockheadsEngine } from '/games/blockheads/pkg/game_blockheads_wasm.js';
import {
  COIN_EXCHANGE_LABELS_KO,
  CUSTOM_RULES_OPTIONS_KO,
  CUSTOM_RULES_PRESETS_KO,
  activityLabel,
  biomeName,
  chestKindName,
  equipSlotName,
  formatCopper,
  formatEvent,
  formatTimeOfDay,
  itemName,
  localizeScoreDetail,
  recipeName,
  seasonName,
  stationName,
  translateError,
  vehicleKindName,
} from '/games/blockheads/locale_ko.js';
import {
  archiveCorruptWorld,
  clearWorld,
  loadWorld,
  resolveSlotKey,
  saveWorld,
} from '/games/blockheads/storage.js';
import {
  minimapPointToTile,
  parseMinimapBytes,
  renderCircularMinimap,
} from '/games/blockheads/minimap.js';
import { createBlockheadsAudio } from '/games/blockheads/audio.js';

const FRUIT_IDS = new Set(['apple', 'coconut', 'coffee_cherry']);
const DEPLOYABLE_VEHICLE_IDS = ['wooden_boat', 'handcar', 'steam_locomotive'];
const LOCOMOTIVE_FUEL_IDS = ['coal', 'charcoal', 'oil', 'fuel', 'wood', 'palm_wood', 'plank'];
const LOCOMOTIVE_FUEL_SET = new Set(LOCOMOTIVE_FUEL_IDS);
const STEAM_GENERATOR_FUEL_IDS = ['coal', 'charcoal', 'oil'];
const STEAM_GENERATOR_FUEL_SET = new Set(STEAM_GENERATOR_FUEL_IDS);
const WORLD_GEN_RULE_KEYS = [
  'world_size',
  'rainfall',
  'temperature',
  'oceans',
  'plants',
  'trees',
  'caves',
  'sky_islands',
  'treasure',
];
const AUTOSAVE_INTERVAL_MS = 4000;
const HUD_SYNC_INTERVAL_MS = 160;
const DRAG_THRESHOLD_PX = 8;

const canvas = document.getElementById('bhCanvas');
const overlayMsg = document.getElementById('bhOverlayMsg');
const timeMetaEl = document.getElementById('bhTimeMeta');
const backendBadge = document.getElementById('bhBackendBadge');
const toastEl = document.getElementById('bhToast');
const scoreTagEl = document.getElementById('bhScoreTag');
const selectedLabelEl = document.getElementById('bhSelectedLabel');
const progressMetaEl = document.getElementById('bhProgressMeta');

const portraitList = document.getElementById('bhPortraitList');
const tcBadge = document.getElementById('bhTcBadge');
const coinBadge = document.getElementById('bhCoinBadge');
const warpBtn = document.getElementById('bhWarpBtn');

const modeActionBtn = document.getElementById('bhModeAction');
const modePlaceBtn = document.getElementById('bhModePlace');
const sleepBtn = document.getElementById('bhSleepBtn');
const meditateBtn = document.getElementById('bhMeditateBtn');
const minimapBtn = document.getElementById('bhMinimapBtn');
const clearQueueBtn = document.getElementById('bhClearQueueBtn');
const zoomInBtn = document.getElementById('bhZoomInBtn');
const zoomOutBtn = document.getElementById('bhZoomOutBtn');
const soundBtn = document.getElementById('bhSoundBtn');
const customRulesBtn = document.getElementById('bhCustomRulesBtn');
const newWorldBtn = document.getElementById('bhNewWorldBtn');

const gearStrip = document.getElementById('bhGearStrip');
const equipRow = document.getElementById('bhEquipRow');
const vehicleRow = document.getElementById('bhVehicleRow');
const inventoryList = document.getElementById('bhInventoryList');

const craftDrawer = document.getElementById('bhCraftDrawer');
const craftTitle = document.getElementById('bhCraftTitle');
const craftLevelTag = document.getElementById('bhCraftLevelTag');
const craftPowerTag = document.getElementById('bhCraftPowerTag');
const craftFuelRow = document.getElementById('bhCraftFuelRow');
const craftJobRow = document.getElementById('bhCraftJobRow');
const portalTeleportRow = document.getElementById('bhPortalTeleportRow');
const stationUpgradeRow = document.getElementById('bhStationUpgradeRow');
const closeCraftBtn = document.getElementById('bhCloseCraftBtn');
const recipeList = document.getElementById('bhRecipeList');

const minimapModal = document.getElementById('bhMinimapModal');
const minimapCanvas = document.getElementById('bhMinimapCanvas');
const minimapMeta = document.getElementById('bhMinimapMeta');
const minimapSnapBtn = document.getElementById('bhMinimapSnapBtn');
const closeMinimapBtn = document.getElementById('bhCloseMinimapBtn');

const chestModal = document.getElementById('bhChestModal');
const chestTitle = document.getElementById('bhChestTitle');
const chestCapTag = document.getElementById('bhChestCapTag');
const chestSlotsEl = document.getElementById('bhChestSlots');
const chestInvSlotsEl = document.getElementById('bhChestInvSlots');
const closeChestBtn = document.getElementById('bhCloseChestBtn');

const tradeModal = document.getElementById('bhTradeModal');
const tradeLevelTag = document.getElementById('bhTradeLevelTag');
const tradeFreeBadge = document.getElementById('bhTradeFreeBadge');
const tradeWalletEl = document.getElementById('bhTradeWallet');
const tradeUpgradeBtn = document.getElementById('bhTradeUpgradeBtn');
const tradeExchangeRow = document.getElementById('bhTradeExchangeRow');
const tradeListingsEl = document.getElementById('bhTradeListings');
const closeTradeBtn = document.getElementById('bhCloseTradeBtn');

const customRulesModal = document.getElementById('bhCustomRulesModal');
const customRulesForm = document.getElementById('bhCustomRulesForm');
const presetRow = document.getElementById('bhPresetRow');
const cancelRulesBtn = document.getElementById('bhCancelRulesBtn');
const closeRulesTopBtn = document.getElementById('bhCloseRulesTopBtn');

const resetModal = document.getElementById('bhResetModal');
const confirmResetBtn = document.getElementById('bhConfirmResetBtn');
const cancelResetBtn = document.getElementById('bhCancelResetBtn');

const submitForm = document.getElementById('bhSubmitForm');
const nickInput = document.getElementById('bhNickInput');
const submitBtn = document.getElementById('bhSubmitBtn');
const submitSummary = document.getElementById('bhSubmitSummary');
const submitStatus = document.getElementById('bhSubmitStatus');
const boardBody = document.getElementById('bhBoardBody');
const refreshBtn = document.getElementById('bhRefreshBtn');

const audio = createBlockheadsAudio();
const reducedMotionMq = window.matchMedia('(prefers-reduced-motion: reduce)');

if (nickInput) {
  nickInput.value = readStorage('archive_nick', '');
}

function parseUrlSeed() {
  const raw = new URLSearchParams(window.location.search).get('seed');
  if (raw === null || raw.trim() === '') return null;
  const parsed = Number(raw);
  if (!Number.isInteger(parsed) || parsed < 0 || parsed > 0xffffffff) {
    return null;
  }
  return parsed >>> 0;
}

const urlSeed = parseUrlSeed();
const slotKey = resolveSlotKey(urlSeed);

let engine = null;
let currentSeed = urlSeed !== null ? urlSeed : ((Math.floor(Math.random() * 900000) + 1000) >>> 0);
let placeMode = false;
let latestHud = null;
let lastMinimapParsed = null;
let lastHudSync = 0;
let lastAutoSave = 0;
let lastInvSig = '';
let lastPortraitSig = '';
let lastCraftSig = '';
let lastChestSig = '';
let lastTradeSig = '';
let lastGearSig = '';
let activeTrainCargoVehicleId = null;
let submittingScore = false;

const keys = new Set();
const activePointers = new Map();
let dragState = null;
let pinchStartDist = 0;
let lastFocusBeforeModal = null;

function showToast(msg) {
  if (toastEl && msg) {
    toastEl.textContent = msg;
  }
}

function isFullModalOpen() {
  return Boolean(
    (minimapModal && !minimapModal.classList.contains('hidden')) ||
    (customRulesModal && !customRulesModal.classList.contains('hidden')) ||
    (resetModal && !resetModal.classList.contains('hidden')) ||
    (chestModal && !chestModal.classList.contains('hidden')) ||
    (tradeModal && !tradeModal.classList.contains('hidden')),
  );
}

function focusInsideModal(modalEl) {
  if (!modalEl) return;
  const focusable = modalEl.querySelector(
    'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
  );
  if (focusable instanceof HTMLElement) {
    try {
      focusable.focus();
      return;
    } catch {
      // Fall through to modal card focus.
    }
  }
  const card = modalEl.querySelector('.bh-modal-card') || modalEl;
  if (card instanceof HTMLElement) {
    if (!card.hasAttribute('tabindex')) {
      card.setAttribute('tabindex', '-1');
    }
    try {
      card.focus();
    } catch {
      // Ignore focus failures in detached contexts.
    }
  }
}

function captureFocusBeforeModal() {
  if (!isFullModalOpen() && document.activeElement instanceof HTMLElement) {
    lastFocusBeforeModal = document.activeElement;
  }
}

function restoreFocusAfterModal() {
  if (isFullModalOpen()) return;
  const prev = lastFocusBeforeModal;
  lastFocusBeforeModal = null;
  if (prev && prev.isConnected && prev instanceof HTMLElement) {
    try {
      prev.focus();
    } catch {
      // Ignore focus restore errors if element is no longer focusable.
    }
  }
}

function closeAllOverlayModals({ closeEngineStation = false } = {}) {
  minimapModal?.classList.add('hidden');
  customRulesModal?.classList.add('hidden');
  resetModal?.classList.add('hidden');
  if (closeEngineStation) {
    const wasTrainCargo = activeTrainCargoVehicleId !== null;
    activeTrainCargoVehicleId = null;
    const stationModalOpen = Boolean(
      (chestModal && !chestModal.classList.contains('hidden')) ||
      (tradeModal && !tradeModal.classList.contains('hidden')),
    );
    if (stationModalOpen && !wasTrainCargo && engine) {
      engine.close_station();
    }
    chestModal?.classList.add('hidden');
    tradeModal?.classList.add('hidden');
    lastChestSig = '';
    lastTradeSig = '';
  }
}

function closeChestOrTrainCargoModal() {
  const wasTrainCargo = activeTrainCargoVehicleId !== null;
  activeTrainCargoVehicleId = null;
  if (!wasTrainCargo && engine) {
    engine.close_station();
  }
  chestModal?.classList.add('hidden');
  lastChestSig = '';
  if (engine) {
    forceHudSync();
  }
  restoreFocusAfterModal();
}

function setPlaceMode(next) {
  placeMode = Boolean(next);
  modeActionBtn?.classList.toggle('active', !placeMode);
  modeActionBtn?.setAttribute('aria-selected', String(!placeMode));
  modeActionBtn?.setAttribute('aria-pressed', String(!placeMode));
  modePlaceBtn?.classList.toggle('active', placeMode);
  modePlaceBtn?.setAttribute('aria-selected', String(placeMode));
  modePlaceBtn?.setAttribute('aria-pressed', String(placeMode));
}

function updateStatBar(containerId, barId, valId, value, suffix = '') {
  const clamped = Math.max(0, Math.min(100, Math.round(Number(value) || 0)));
  const container = document.getElementById(containerId);
  const bar = document.getElementById(barId);
  const label = document.getElementById(valId);
  if (container) {
    container.setAttribute('aria-valuenow', String(clamped));
  }
  if (bar) {
    bar.style.width = `${clamped}%`;
  }
  if (label) {
    label.textContent = `${clamped}${suffix}`;
  }
}

function portraitColorForSeed(seed) {
  const palette = ['#2563eb', '#15803d', '#b45309', '#7c3aed', '#be123c'];
  return palette[Math.abs(Number(seed) || 0) % palette.length];
}

function renderPortraits(hud) {
  if (!portraitList) return;
  const bhs = Array.isArray(hud.blockheads) ? hud.blockheads : [];
  const sig = JSON.stringify({
    active: hud.active_blockhead,
    list: bhs.map((b) => ({
      id: b.id,
      name: b.name,
      hp: Math.round(b.stats?.health || 0),
      act: b.activity?.kind || 'idle',
      q: b.queue_len || 0,
    })),
  });
  if (sig === lastPortraitSig) return;
  lastPortraitSig = sig;

  portraitList.innerHTML = '';
  bhs.slice(0, 5).forEach((bh, idx) => {
    const isActive = idx === hud.active_blockhead;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.dataset.testid = `bh-bh-btn-${idx}`;
    btn.className = `bh-portrait-btn${isActive ? ' active' : ''}`;
    btn.setAttribute('aria-pressed', String(isActive));
    btn.setAttribute('data-active', String(isActive));

    const dot = document.createElement('span');
    dot.className = 'bh-portrait-dot';
    dot.setAttribute('aria-hidden', 'true');
    dot.style.background = portraitColorForSeed(bh.style_seed + idx);

    const nameSpan = document.createElement('span');
    nameSpan.className = 'bh-portrait-label';
    nameSpan.textContent = `BH ${idx + 1}`;

    const stateSpan = document.createElement('span');
    stateSpan.className = 'bh-portrait-state';
    const queueSuffix = bh.queue_len > 0 ? ` · ${bh.queue_len}` : '';
    stateSpan.textContent = `${activityLabel(bh.activity)}${queueSuffix}`;

    btn.append(dot, nameSpan, stateSpan);
    btn.addEventListener('click', () => {
      if (!engine) return;
      audio.unlock();
      engine.select_blockhead(idx);
      forceHudSync();
      engine.render_only();
    });
    portraitList.appendChild(btn);
  });
}

function updateWarpControl(hud) {
  if (!warpBtn) return;
  const bhs = Array.isArray(hud.blockheads) ? hud.blockheads : [];
  if (!hud.can_warp_more || bhs.length >= 5) {
    warpBtn.disabled = true;
    warpBtn.textContent = '최대 5명 완료';
    warpBtn.title = '블록헤드 최대 인원(5명)에 도달했습니다.';
    return;
  }

  const tcCost = Number(hud.next_warp_tc_cost || 50);
  const haveTc = Number(hud.time_crystals || 0);
  const activeFruit = (hud.inventory || []).reduce(
    (sum, slot) => (FRUIT_IDS.has(slot.item) ? sum + Number(slot.qty || 0) : sum),
    0,
  );
  const insufficientTc = haveTc < tcCost;
  const insufficientSoloFruit = bhs.length === 1 && activeFruit < 5;

  if (insufficientTc || insufficientSoloFruit) {
    warpBtn.disabled = true;
    warpBtn.textContent = `소환 (${tcCost} TC · 과일 5 필요)`;
    warpBtn.title = `스폰 포털 소환 비용: ${tcCost} TC · 과일 5개 (현재 ${haveTc} TC)`;
  } else {
    warpBtn.disabled = false;
    warpBtn.textContent = `소환 (${tcCost} TC · 과일 5)`;
    warpBtn.title = `스폰 포털에서 ${bhs.length + 1}번째 블록헤드를 소환합니다.`;
  }
}

function resolveLocomotiveFuelItem(inv) {
  const list = Array.isArray(inv) ? inv : [];
  const selected = list.find((s) => s.selected && LOCOMOTIVE_FUEL_SET.has(s.item));
  if (selected) return selected.item;
  return LOCOMOTIVE_FUEL_IDS.find((id) => list.some((s) => s.item === id)) || null;
}

function resolveSteamGeneratorFuelItem(inv) {
  const list = Array.isArray(inv) ? inv : [];
  const selected = list.find((s) => s.selected && STEAM_GENERATOR_FUEL_SET.has(s.item));
  if (selected) return selected.item;
  return STEAM_GENERATOR_FUEL_IDS.find((id) => list.some((s) => s.item === id)) || null;
}

function steamGeneratorHudSig(gen) {
  if (!gen) return null;
  return {
    x: Number(gen.x),
    y: Number(gen.y),
    coal: Number(gen.coal || 0),
    charcoal: Number(gen.charcoal || 0),
    oil: Number(gen.oil || 0),
    is_running: Boolean(gen.is_running),
  };
}

function findReachableTrainCargoVehicle(hud, vehicleId) {
  if (vehicleId === null || vehicleId === undefined || !hud) return null;
  const candidates = [hud.active_vehicle, hud.nearby_vehicle].filter(Boolean);
  return (
    candidates.find(
      (v) =>
        v.id === vehicleId &&
        v.kind === 'steam_locomotive' &&
        Number(v.freight_cars || 0) > 0,
    ) || null
  );
}

function vehicleHudSig(v) {
  if (!v) return null;
  const cargoSlots = Array.isArray(v.cargo_slots) ? v.cargo_slots : [];
  return {
    id: v.id,
    kind: v.kind,
    fuel: Math.round(Number(v.fuel || 0)),
    max_fuel: Math.round(Number(v.max_fuel || 0)),
    passenger_cars: Number(v.passenger_cars || 0),
    freight_cars: Number(v.freight_cars || 0),
    rider_count: Number(v.rider_count || 0),
    cargo_capacity: Number(v.cargo_capacity || 0),
    cargo_slots: cargoSlots.map((s) => (s ? `${s.item}:${s.qty}:${s.durability ?? ''}` : '')),
  };
}

function renderGearAndVehicles(hud, activeBh) {
  if (!gearStrip || !equipRow || !vehicleRow) return;
  const equipment = Array.isArray(hud.equipment) ? hud.equipment : [];
  const inv = Array.isArray(hud.inventory) ? hud.inventory : [];
  const jetpackEquipped = Boolean(activeBh?.jetpack_equipped);
  const vehicle = hud.active_vehicle || null;
  const nearbyVehicle = hud.nearby_vehicle || null;
  const nearbyGen = hud.nearby_steam_generator || null;
  const hasDeployableVehicle = inv.some((s) => DEPLOYABLE_VEHICLE_IDS.includes(s.item));
  const loco =
    vehicle && vehicle.kind === 'steam_locomotive'
      ? vehicle
      : nearbyVehicle && nearbyVehicle.kind === 'steam_locomotive'
        ? nearbyVehicle
        : null;
  const hasPassengerCar = Boolean(loco) && inv.some((s) => s.item === 'passenger_car');
  const hasFreightCar = Boolean(loco) && inv.some((s) => s.item === 'freight_car');
  const locoFuelChoice = loco ? resolveLocomotiveFuelItem(inv) : null;
  const genFuelChoice = nearbyGen ? resolveSteamGeneratorFuelItem(inv) : null;
  const showStrip =
    equipment.length > 0 ||
    jetpackEquipped ||
    Boolean(vehicle) ||
    Boolean(nearbyVehicle) ||
    Boolean(nearbyGen) ||
    hasDeployableVehicle;
  gearStrip.classList.toggle('hidden', !showStrip);
  if (!showStrip) {
    lastGearSig = '';
    return;
  }

  const sig = JSON.stringify({
    equipment,
    jetpackEquipped,
    flying: activeBh?.activity?.kind === 'flying',
    fuel: Math.round((activeBh?.jetpack_fuel || 0) * 10),
    vehicle: vehicleHudSig(vehicle),
    nearbyVehicle: vehicleHudSig(nearbyVehicle),
    nearbyGen: steamGeneratorHudSig(nearbyGen),
    hasDeployableVehicle,
    hasPassengerCar,
    hasFreightCar,
    locoFuelChoice,
    genFuelChoice,
  });
  if (sig === lastGearSig) return;
  lastGearSig = sig;

  equipRow.innerHTML = '';
  for (const eq of equipment) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'util-btn bh-gear-btn';
    const durText =
      eq.durability !== null && eq.durability !== undefined && eq.max_durability
        ? ` (${eq.durability}/${eq.max_durability})`
        : '';
    btn.textContent = `${equipSlotName(eq.slot)}: ${itemName(eq.item)}${durText} 해제`;
    btn.addEventListener('click', () => {
      if (!engine) return;
      try {
        engine.unequip_slot(eq.slot);
        showToast(`${itemName(eq.item)} 장착을 해제했습니다.`);
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
      }
    });
    equipRow.appendChild(btn);
  }

  vehicleRow.innerHTML = '';
  if (jetpackEquipped) {
    const isFlying = activeBh?.activity?.kind === 'flying';
    const flyBtn = document.createElement('button');
    flyBtn.type = 'button';
    flyBtn.className = `util-btn bh-gear-btn${isFlying ? ' active' : ''}`;
    flyBtn.setAttribute('aria-pressed', String(isFlying));
    flyBtn.textContent = isFlying ? '제트팩 착륙' : '제트팩 비행';
    flyBtn.addEventListener('click', () => {
      if (!engine) return;
      try {
        const nowFlying = engine.try_toggle_jetpack_flight();
        showToast(
          nowFlying
            ? '제트팩 비행을 시작했습니다.'
            : '제트팩 비행을 종료하고 착륙했습니다.',
        );
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
        forceHudSync();
      }
    });
    vehicleRow.appendChild(flyBtn);

    const refuelBtn = document.createElement('button');
    refuelBtn.type = 'button';
    refuelBtn.className = 'util-btn bh-gear-btn';
    refuelBtn.textContent = '제트팩 연료 보충';
    refuelBtn.addEventListener('click', () => {
      if (!engine) return;
      try {
        const nextFuel = engine.refuel_jetpack();
        showToast(`제트팩 연료를 보충했습니다 (${nextFuel.toFixed(1)} / 10).`);
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
      }
    });
    vehicleRow.appendChild(refuelBtn);
  }

  if (vehicle || nearbyVehicle || hasDeployableVehicle) {
    const vehBtn = document.createElement('button');
    vehBtn.type = 'button';
    vehBtn.className = 'util-btn bh-gear-btn';
    vehBtn.textContent = vehicle
      ? `${vehicleKindName(vehicle.kind)} 하차`
      : nearbyVehicle
        ? `${vehicleKindName(nearbyVehicle.kind)} 탑승`
        : '보트·열차 탑승/배치';
    vehBtn.addEventListener('click', () => {
      if (!engine) return;
      try {
        const action = engine.try_board_or_exit_vehicle();
        showToast(action === 'exited' ? '탈것에서 하차했습니다.' : '탈것에 탑승했습니다.');
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
        forceHudSync();
      }
    });
    vehicleRow.appendChild(vehBtn);
  }

  if (loco) {
    const locoId = loco.id;
    const fuelNow = Math.round(Number(loco.fuel || 0));
    const fuelMax = Math.round(Number(loco.max_fuel || 100));
    const locoRefuelBtn = document.createElement('button');
    locoRefuelBtn.type = 'button';
    locoRefuelBtn.className = 'util-btn bh-gear-btn';
    locoRefuelBtn.textContent = `기관차 연료 보충 (${fuelNow}/${fuelMax})`;
    locoRefuelBtn.addEventListener('click', () => {
      if (!engine) return;
      const curInv = Array.isArray(latestHud?.inventory) ? latestHud.inventory : inv;
      const fuelItem = resolveLocomotiveFuelItem(curInv);
      if (!fuelItem) {
        showToast('기관차 연료(석탄·목탄·석유·연료·목재)가 없습니다.');
        return;
      }
      try {
        engine.refuel_vehicle(locoId, fuelItem, 1);
        showToast('증기 기관차에 연료를 보충했습니다.');
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
        forceHudSync();
      }
    });
    vehicleRow.appendChild(locoRefuelBtn);

    if (hasPassengerCar) {
      const couplePassBtn = document.createElement('button');
      couplePassBtn.type = 'button';
      couplePassBtn.className = 'util-btn bh-gear-btn';
      couplePassBtn.textContent = '객차 연결';
      couplePassBtn.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.couple_train_car(locoId, 'passenger_car');
          showToast('증기 기관차에 객차를 연결했습니다.');
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
          forceHudSync();
        }
      });
      vehicleRow.appendChild(couplePassBtn);
    }

    if (hasFreightCar) {
      const coupleFreightBtn = document.createElement('button');
      coupleFreightBtn.type = 'button';
      coupleFreightBtn.className = 'util-btn bh-gear-btn';
      coupleFreightBtn.textContent = '화물칸 연결';
      coupleFreightBtn.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.couple_train_car(locoId, 'freight_car');
          showToast('증기 기관차에 화물칸을 연결했습니다.');
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
          forceHudSync();
        }
      });
      vehicleRow.appendChild(coupleFreightBtn);
    }

    if (Number(loco.freight_cars || 0) > 0) {
      const cargoSlots = Array.isArray(loco.cargo_slots) ? loco.cargo_slots : [];
      const usedSlots = cargoSlots.filter(Boolean).length;
      const cargoCap = Number(loco.cargo_capacity || cargoSlots.length || 0);
      const cargoBtn = document.createElement('button');
      cargoBtn.type = 'button';
      cargoBtn.className = 'util-btn bh-gear-btn';
      cargoBtn.textContent = `화물칸 적재함 (${usedSlots}/${cargoCap})`;
      cargoBtn.addEventListener('click', () => {
        if (!engine) return;
        audio.unlock();
        if (latestHud?.active_station) {
          engine.close_station();
        }
        activeTrainCargoVehicleId = locoId;
        lastChestSig = '';
        forceHudSync();
      });
      vehicleRow.appendChild(cargoBtn);
    }
  }

  if (nearbyGen) {
    const genX = nearbyGen.x;
    const genY = nearbyGen.y;
    const totalFuel =
      Number(nearbyGen.coal || 0) +
      Number(nearbyGen.charcoal || 0) +
      Number(nearbyGen.oil || 0);
    const runningSuffix = nearbyGen.is_running ? ' · 가동 중' : '';
    const genBtn = document.createElement('button');
    genBtn.type = 'button';
    genBtn.className = 'util-btn bh-gear-btn';
    genBtn.textContent = `증기 발전기 연료 보충 (${totalFuel})${runningSuffix}`;
    genBtn.addEventListener('click', () => {
      if (!engine) return;
      const curInv = Array.isArray(latestHud?.inventory) ? latestHud.inventory : inv;
      const fuelItem = resolveSteamGeneratorFuelItem(curInv);
      if (!fuelItem) {
        showToast('증기 발전기 연료(석탄·목탄·석유)가 없습니다.');
        return;
      }
      try {
        engine.load_steam_generator(genX, genY, fuelItem, 1);
        showToast('증기 발전기에 연료를 보충했습니다.');
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
        forceHudSync();
      }
    });
    vehicleRow.appendChild(genBtn);
  }
}

function renderInventory(hud) {
  if (!inventoryList) return;
  const inv = Array.isArray(hud.inventory) ? hud.inventory : [];
  const sig = JSON.stringify(inv);
  if (sig === lastInvSig) return;
  lastInvSig = sig;

  inventoryList.innerHTML = '';
  if (inv.length === 0) {
    const empty = document.createElement('span');
    empty.className = 'empty-note';
    empty.textContent = '가방이 비어 있습니다.';
    inventoryList.appendChild(empty);
    return;
  }

  for (const slot of inv) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `bh-inv-slot${slot.selected ? ' active' : ''}${slot.edible ? ' edible' : ''}`;
    btn.setAttribute('aria-pressed', String(Boolean(slot.selected)));

    const nameSpan = document.createElement('span');
    nameSpan.className = 'bh-inv-name';
    nameSpan.textContent = itemName(slot.item);

    const qtySpan = document.createElement('span');
    qtySpan.className = 'bh-inv-qty';
    if (slot.durability !== null && slot.durability !== undefined && slot.max_durability) {
      qtySpan.textContent = `${slot.durability}/${slot.max_durability}`;
    } else {
      qtySpan.textContent = `×${slot.qty}`;
    }

    btn.append(nameSpan, qtySpan);
    btn.addEventListener('click', () => {
      if (!engine) return;
      audio.unlock();
      if (placeMode && slot.placeable) {
        engine.select_slot_for_place(slot.slot);
      } else {
        engine.select_slot(slot.slot);
      }
      forceHudSync();
    });
    inventoryList.appendChild(btn);
  }
}

function renderCraftDrawer(hud) {
  if (!craftDrawer || !recipeList) return;
  const station = hud.active_station;
  const showDrawer = Boolean(station && station !== 'chest' && station !== 'trade_portal');
  if (!showDrawer) {
    craftDrawer.classList.add('hidden');
    lastCraftSig = '';
    return;
  }

  const stState = hud.active_station_state || null;
  const recipes = Array.isArray(hud.recipes) ? hud.recipes : [];
  const portals = Array.isArray(hud.portal_destinations) ? hud.portal_destinations : [];
  const sig = JSON.stringify({
    station,
    level: hud.active_station_level,
    stState,
    recipes,
    portals,
    tc: hud.time_crystals,
  });
  if (sig === lastCraftSig) return;
  lastCraftSig = sig;

  craftDrawer.classList.remove('hidden');
  if (craftTitle) craftTitle.textContent = stationName(station);
  if (craftLevelTag) {
    const maxLv = stState?.max_level || 1;
    craftLevelTag.textContent = `Lv.${hud.active_station_level || 1} / ${maxLv}`;
  }

  if (craftPowerTag) {
    if (stState?.requires_electricity) {
      craftPowerTag.classList.remove('hidden');
      craftPowerTag.textContent = stState.powered ? '전력 공급 중' : '전력 필요';
      craftPowerTag.classList.toggle('is-warn', !stState.powered);
    } else {
      craftPowerTag.classList.add('hidden');
    }
  }

  if (craftFuelRow) {
    if (stState?.requires_fuel) {
      craftFuelRow.classList.remove('hidden');
      craftFuelRow.innerHTML = '';
      const label = document.createElement('span');
      label.className = 'stage-tag';
      label.textContent = `연료: ${Math.round(stState.fuel_units || 0)} / 200`;
      craftFuelRow.appendChild(label);

      for (const fuelId of ['wood', 'charcoal', 'coal']) {
        const stokeBtn = document.createElement('button');
        stokeBtn.type = 'button';
        stokeBtn.className = 'util-btn';
        stokeBtn.textContent = `${itemName(fuelId)} 투입`;
        stokeBtn.addEventListener('click', () => {
          if (!engine) return;
          try {
            const units = engine.stoke_active_station(fuelId, 1);
            showToast(`${itemName(fuelId)}을(를) 투입했습니다 (연료 ${Math.round(units)}).`);
            saveWorldNow();
            forceHudSync();
          } catch (err) {
            showToast(translateError(err));
          }
        });
        craftFuelRow.appendChild(stokeBtn);
      }
    } else {
      craftFuelRow.classList.add('hidden');
    }
  }

  if (craftJobRow) {
    const job = stState?.active_job || null;
    if (job) {
      craftJobRow.classList.remove('hidden');
      craftJobRow.innerHTML = '';
      const total = Math.max(0.1, Number(job.total_secs) || 1);
      const rem = Math.max(0, Number(job.remaining_secs) || 0);
      const pct = Math.max(0, Math.min(100, Math.round(((total - rem) / total) * 100)));
      const info = document.createElement('span');
      info.className = 'stage-tag';
      const pausedNote = job.paused_no_power
        ? ' (전력 대기)'
        : job.paused_no_fuel
          ? ' (연료 대기)'
          : '';
      info.textContent = `진행 중 ${pct}% (${rem.toFixed(1)}초 남음)${pausedNote}`;
      craftJobRow.appendChild(info);

      const tcBtn = document.createElement('button');
      tcBtn.type = 'button';
      tcBtn.className = 'util-btn';
      tcBtn.textContent = 'TC 즉시 완료';
      tcBtn.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.finish_craft_with_tc();
          showToast('타임 크리스탈로 제작을 즉시 완료했습니다.');
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      craftJobRow.appendChild(tcBtn);
    } else {
      craftJobRow.classList.add('hidden');
    }
  }

  if (portalTeleportRow) {
    if (station === 'portal' && portals.length > 1) {
      portalTeleportRow.classList.remove('hidden');
      portalTeleportRow.innerHTML = '';
      const label = document.createElement('span');
      label.className = 'stage-tag';
      label.textContent = '포털 이동:';
      portalTeleportRow.appendChild(label);
      portals.forEach((p, idx) => {
        const tpBtn = document.createElement('button');
        tpBtn.type = 'button';
        tpBtn.className = 'util-btn';
        tpBtn.textContent = `포털 ${idx + 1} (${p.x}, ${p.y})`;
        tpBtn.addEventListener('click', () => {
          if (!engine) return;
          try {
            engine.teleport_to_portal(p.x, p.y);
            showToast(`포털 ${idx + 1}(으)로 순간이동했습니다.`);
            saveWorldNow();
            forceHudSync();
          } catch (err) {
            showToast(translateError(err));
          }
        });
        portalTeleportRow.appendChild(tpBtn);
      });
    } else {
      portalTeleportRow.classList.add('hidden');
    }
  }

  if (stationUpgradeRow) {
    const upg = stState?.upgrade || null;
    if (upg) {
      stationUpgradeRow.classList.remove('hidden');
      stationUpgradeRow.innerHTML = '';
      const parts = (upg.ingredients || []).map(
        (ing) => `${itemName(ing.item)} ${ing.have}/${ing.need}`,
      );
      if (upg.tc_cost > 0) parts.push(`${upg.tc_cost} TC`);
      if (upg.coin_copper_cost > 0) parts.push(formatCopper(upg.coin_copper_cost));

      const desc = document.createElement('span');
      desc.className = 'bh-recipe-ing';
      desc.textContent = `Lv.${upg.target_level} 업그레이드: ${parts.join(' · ')}`;

      const upgBtn = document.createElement('button');
      upgBtn.type = 'button';
      upgBtn.className = 'util-btn';
      upgBtn.textContent = `Lv.${upg.target_level} 업그레이드`;
      upgBtn.disabled = !upg.can_upgrade;
      upgBtn.addEventListener('click', () => {
        if (!engine) return;
        try {
          const nextLv = engine.upgrade_active_station();
          showToast(`${stationName(station)}을(를) Lv.${nextLv}(으)로 업그레이드했습니다!`);
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      stationUpgradeRow.append(desc, upgBtn);
    } else {
      stationUpgradeRow.classList.add('hidden');
    }
  }

  recipeList.innerHTML = '';
  for (const r of recipes) {
    const card = document.createElement('div');
    card.className = 'bh-recipe-card';

    const info = document.createElement('div');
    info.className = 'bh-recipe-info';
    const title = document.createElement('strong');
    title.textContent = recipeName(r);

    const ingParts = (r.ingredients || []).map(
      (i) => `${itemName(i.item)} ${i.have}/${i.need}`,
    );
    if (r.tc_cost > 0) ingParts.push(`${r.tc_cost} TC`);
    if (r.fuel_cost > 0) ingParts.push(`연료 ${Math.round(r.fuel_cost)}`);
    if (r.requires_electricity) ingParts.push('전력');
    const ingSpan = document.createElement('span');
    ingSpan.className = 'bh-recipe-ing';
    ingSpan.textContent = ingParts.join(' · ') || '즉시 제작';

    info.append(title, ingSpan);

    const craftBtn = document.createElement('button');
    craftBtn.type = 'button';
    craftBtn.className = 'util-btn bh-craft-btn';
    craftBtn.textContent = '제작';
    craftBtn.disabled = !r.can_craft;
    craftBtn.addEventListener('click', () => {
      if (!engine) return;
      audio.unlock();
      try {
        engine.craft_detailed(r.id);
        showToast(`${recipeName(r)} 제작을 시작했습니다.`);
        forceHudSync();
        saveWorldNow();
      } catch (err) {
        showToast(translateError(err));
      }
    });

    card.append(info, craftBtn);
    recipeList.appendChild(card);
  }
}

function renderChestModal(hud) {
  if (!chestModal || !chestSlotsEl || !chestInvSlotsEl) return;
  const chest = hud.active_chest || null;
  if (chest) {
    activeTrainCargoVehicleId = null;
  }
  const trainCargo = !chest
    ? findReachableTrainCargoVehicle(hud, activeTrainCargoVehicleId)
    : null;
  if (!chest && !trainCargo) {
    activeTrainCargoVehicleId = null;
    const wasOpen = !chestModal.classList.contains('hidden');
    chestModal.classList.add('hidden');
    lastChestSig = '';
    if (wasOpen) {
      restoreFocusAfterModal();
    }
    return;
  }

  const inv = Array.isArray(hud.inventory) ? hud.inventory : [];
  const leftHeading = chestSlotsEl.previousElementSibling;

  if (trainCargo) {
    const cargoSlots = Array.isArray(trainCargo.cargo_slots) ? trainCargo.cargo_slots : [];
    const cargoCap = Number(trainCargo.cargo_capacity || cargoSlots.length || 0);
    const usedSlots = cargoSlots.filter(Boolean).length;
    const sig = JSON.stringify({
      mode: 'train_cargo',
      vehicleId: trainCargo.id,
      cargoSlots,
      cargoCap,
      inv,
    });
    if (sig === lastChestSig) return;
    lastChestSig = sig;

    const wasHidden = chestModal.classList.contains('hidden');
    if (wasHidden) {
      captureFocusBeforeModal();
      closeAllOverlayModals({ closeEngineStation: false });
      tradeModal?.classList.add('hidden');
      lastTradeSig = '';
      keys.clear();
    }
    chestModal.classList.remove('hidden');
    if (wasHidden) {
      focusInsideModal(chestModal);
    }
    if (chestTitle) chestTitle.textContent = '화물칸 적재함';
    if (chestCapTag) chestCapTag.textContent = `${usedSlots} / ${cargoCap}`;
    if (leftHeading) leftHeading.textContent = '화물칸 내부 (꺼내기)';

    const vehicleId = trainCargo.id;
    chestSlotsEl.innerHTML = '';
    if (usedSlots === 0) {
      const empty = document.createElement('p');
      empty.className = 'empty-note';
      empty.textContent = '화물칸이 비어 있습니다.';
      chestSlotsEl.appendChild(empty);
    } else {
      for (let slotIdx = 0; slotIdx < cargoCap; slotIdx += 1) {
        const stack = cargoSlots[slotIdx] || null;
        if (!stack) continue;
        const row = document.createElement('div');
        row.className = 'bh-transfer-row';
        const label = document.createElement('span');
        label.textContent = `${itemName(stack.item)} ×${stack.qty}`;
        const btns = document.createElement('div');
        btns.className = 'bh-transfer-btns';
        const takeOne = document.createElement('button');
        takeOne.type = 'button';
        takeOne.className = 'util-btn';
        takeOne.textContent = '1개 꺼내기';
        takeOne.addEventListener('click', () => {
          if (!engine) return;
          try {
            engine.train_cargo_transfer(vehicleId, slotIdx, false, 1);
            saveWorldNow();
            forceHudSync();
          } catch (err) {
            showToast(translateError(err));
            forceHudSync();
          }
        });
        const takeAll = document.createElement('button');
        takeAll.type = 'button';
        takeAll.className = 'util-btn';
        takeAll.textContent = '전체 꺼내기';
        takeAll.addEventListener('click', () => {
          if (!engine) return;
          try {
            engine.train_cargo_transfer(vehicleId, slotIdx, false, stack.qty);
            saveWorldNow();
            forceHudSync();
          } catch (err) {
            showToast(translateError(err));
            forceHudSync();
          }
        });
        btns.append(takeOne, takeAll);
        row.append(label, btns);
        chestSlotsEl.appendChild(row);
      }
    }

    chestInvSlotsEl.innerHTML = '';
    if (inv.length === 0) {
      const empty = document.createElement('p');
      empty.className = 'empty-note';
      empty.textContent = '가방에 보관할 아이템이 없습니다.';
      chestInvSlotsEl.appendChild(empty);
    } else {
      for (const s of inv) {
        const row = document.createElement('div');
        row.className = 'bh-transfer-row';
        const label = document.createElement('span');
        label.textContent = `${itemName(s.item)} ×${s.qty}`;
        const btns = document.createElement('div');
        btns.className = 'bh-transfer-btns';
        const putOne = document.createElement('button');
        putOne.type = 'button';
        putOne.className = 'util-btn';
        putOne.textContent = '1개 보관';
        putOne.addEventListener('click', () => {
          if (!engine) return;
          try {
            engine.train_cargo_transfer(vehicleId, s.slot, true, 1);
            saveWorldNow();
            forceHudSync();
          } catch (err) {
            showToast(translateError(err));
            forceHudSync();
          }
        });
        const putAll = document.createElement('button');
        putAll.type = 'button';
        putAll.className = 'util-btn';
        putAll.textContent = '전체 보관';
        putAll.addEventListener('click', () => {
          if (!engine) return;
          try {
            engine.train_cargo_transfer(vehicleId, s.slot, true, s.qty);
            saveWorldNow();
            forceHudSync();
          } catch (err) {
            showToast(translateError(err));
            forceHudSync();
          }
        });
        btns.append(putOne, putAll);
        row.append(label, btns);
        chestInvSlotsEl.appendChild(row);
      }
    }
    return;
  }

  const sig = JSON.stringify({ chest, inv });
  if (sig === lastChestSig) return;
  lastChestSig = sig;

  const wasHidden = chestModal.classList.contains('hidden');
  if (wasHidden) {
    captureFocusBeforeModal();
    closeAllOverlayModals({ closeEngineStation: false });
    tradeModal?.classList.add('hidden');
    lastTradeSig = '';
    keys.clear();
  }
  chestModal.classList.remove('hidden');
  if (wasHidden) {
    focusInsideModal(chestModal);
  }
  if (chestTitle) chestTitle.textContent = chestKindName(chest.kind);
  if (chestCapTag) chestCapTag.textContent = `${chest.slots.length} / ${chest.capacity}`;
  if (leftHeading) leftHeading.textContent = '상자 내부 (꺼내기)';

  chestSlotsEl.innerHTML = '';
  if (chest.slots.length === 0) {
    const empty = document.createElement('p');
    empty.className = 'empty-note';
    empty.textContent = '상자가 비어 있습니다.';
    chestSlotsEl.appendChild(empty);
  } else {
    for (const s of chest.slots) {
      const row = document.createElement('div');
      row.className = 'bh-transfer-row';
      const label = document.createElement('span');
      label.textContent = `${itemName(s.item)} ×${s.qty}`;
      const btns = document.createElement('div');
      btns.className = 'bh-transfer-btns';
      const takeOne = document.createElement('button');
      takeOne.type = 'button';
      takeOne.className = 'util-btn';
      takeOne.textContent = '1개 꺼내기';
      takeOne.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.chest_transfer(s.slot, false, 1);
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      const takeAll = document.createElement('button');
      takeAll.type = 'button';
      takeAll.className = 'util-btn';
      takeAll.textContent = '전부';
      takeAll.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.chest_transfer(s.slot, false, s.qty);
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      btns.append(takeOne, takeAll);
      row.append(label, btns);
      chestSlotsEl.appendChild(row);
    }
  }

  chestInvSlotsEl.innerHTML = '';
  if (inv.length === 0) {
    const empty = document.createElement('p');
    empty.className = 'empty-note';
    empty.textContent = '가방에 보관할 아이템이 없습니다.';
    chestInvSlotsEl.appendChild(empty);
  } else {
    for (const s of inv) {
      const row = document.createElement('div');
      row.className = 'bh-transfer-row';
      const label = document.createElement('span');
      label.textContent = `${itemName(s.item)} ×${s.qty}`;
      const btns = document.createElement('div');
      btns.className = 'bh-transfer-btns';
      const putOne = document.createElement('button');
      putOne.type = 'button';
      putOne.className = 'util-btn';
      putOne.textContent = '1개 보관';
      putOne.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.chest_transfer(s.slot, true, 1);
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      const putAll = document.createElement('button');
      putAll.type = 'button';
      putAll.className = 'util-btn';
      putAll.textContent = '전부';
      putAll.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.chest_transfer(s.slot, true, s.qty);
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      btns.append(putOne, putAll);
      row.append(label, btns);
      chestInvSlotsEl.appendChild(row);
    }
  }
}

function renderTradeModal(hud) {
  if (!tradeModal || !tradeListingsEl) return;
  const trade = hud.trade_snapshot || null;
  if (!trade) {
    const wasOpen = !tradeModal.classList.contains('hidden');
    tradeModal.classList.add('hidden');
    lastTradeSig = '';
    if (wasOpen) {
      restoreFocusAfterModal();
    }
    return;
  }

  const sig = JSON.stringify(trade);
  if (sig === lastTradeSig) return;
  lastTradeSig = sig;

  const wasHidden = tradeModal.classList.contains('hidden');
  if (wasHidden) {
    captureFocusBeforeModal();
    closeAllOverlayModals({ closeEngineStation: false });
    activeTrainCargoVehicleId = null;
    chestModal?.classList.add('hidden');
    lastChestSig = '';
    keys.clear();
  }
  tradeModal.classList.remove('hidden');
  if (wasHidden) {
    focusInsideModal(tradeModal);
  }
  if (tradeLevelTag) tradeLevelTag.textContent = `Lv.${trade.level} / ${trade.max_level}`;
  if (tradeFreeBadge) tradeFreeBadge.classList.toggle('hidden', !trade.free_trade);
  if (tradeWalletEl) tradeWalletEl.textContent = `지갑: ${formatCopper(trade.total_copper)}`;
  if (tradeUpgradeBtn) {
    const canUp = trade.level < trade.max_level;
    tradeUpgradeBtn.disabled = !canUp;
    tradeUpgradeBtn.textContent = canUp ? `Lv.${trade.level + 1} 업그레이드` : '최대 레벨';
  }

  if (tradeExchangeRow) {
    tradeExchangeRow.innerHTML = '';
    const quickModes = [
      'deposit_inventory_coins',
      'copper_ingot_to_coins',
      'gold_ingot_to_coins',
      'platinum_ingot_to_coins',
    ];
    for (const mode of quickModes) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'util-btn';
      btn.textContent = COIN_EXCHANGE_LABELS_KO[mode] || mode;
      btn.addEventListener('click', () => {
        if (!engine) return;
        try {
          engine.exchange_coins(mode, 1);
          showToast(`${COIN_EXCHANGE_LABELS_KO[mode]} 환전을 완료했습니다.`);
          saveWorldNow();
          forceHudSync();
        } catch (err) {
          showToast(translateError(err));
        }
      });
      tradeExchangeRow.appendChild(btn);
    }
  }

  tradeListingsEl.innerHTML = '';
  for (const item of trade.listings || []) {
    const row = document.createElement('div');
    row.className = 'bh-trade-row';

    const info = document.createElement('div');
    info.className = 'bh-recipe-info';
    const nameEl = document.createElement('strong');
    nameEl.textContent = `${itemName(item.item)}${item.owned_qty > 0 ? ` (보유 ${item.owned_qty})` : ''}`;
    const priceEl = document.createElement('span');
    priceEl.className = 'bh-recipe-ing';
    priceEl.textContent = item.unlocked
      ? `구매 ${formatCopper(item.buy_copper)} · 판매 ${formatCopper(item.sell_copper)}`
      : `트레이드 포털 Lv.${item.min_portal_level} 필요`;
    info.append(nameEl, priceEl);

    const actions = document.createElement('div');
    actions.className = 'bh-transfer-btns';

    const buyBtn = document.createElement('button');
    buyBtn.type = 'button';
    buyBtn.className = 'util-btn';
    buyBtn.textContent = '구매';
    buyBtn.disabled = !item.unlocked || (!trade.free_trade && trade.total_copper < item.buy_copper);
    buyBtn.addEventListener('click', () => {
      if (!engine) return;
      try {
        engine.trade_buy(item.item, 1);
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
      }
    });

    const sellBtn = document.createElement('button');
    sellBtn.type = 'button';
    sellBtn.className = 'util-btn';
    sellBtn.textContent = '판매';
    sellBtn.disabled = !item.unlocked || item.owned_qty < 1;
    sellBtn.addEventListener('click', () => {
      if (!engine) return;
      try {
        engine.trade_sell(item.item, 1);
        saveWorldNow();
        forceHudSync();
      } catch (err) {
        showToast(translateError(err));
      }
    });

    actions.append(buyBtn, sellBtn);
    row.append(info, actions);
    tradeListingsEl.appendChild(row);
  }
}

function syncHud(hud) {
  latestHud = hud;
  const bhs = Array.isArray(hud.blockheads) ? hud.blockheads : [];
  const activeBh = bhs[hud.active_blockhead] || bhs[0] || null;
  const stats = activeBh?.stats || {};
  const activityKind = activeBh?.activity?.kind || 'idle';

  if (timeMetaEl) {
    const timeStr = formatTimeOfDay(hud.hour, hud.minute, hud.is_daytime);
    const scaleSuffix = hud.time_scale > 1.1 ? ` (${Math.round(hud.time_scale)}×)` : '';
    const customSuffix = hud.custom_rules_enabled ? ' · 커스텀' : '';
    timeMetaEl.textContent = `${hud.day}일차 · ${seasonName(hud.season)} · ${timeStr}${scaleSuffix} · ${biomeName(hud.biome)}${customSuffix}`;
  }

  if (tcBadge) tcBadge.textContent = `${hud.time_crystals || 0} TC`;
  if (coinBadge) {
    const w = hud.coin_wallet || { platinum: 0, gold: 0, copper: 0 };
    const totalCopper = (w.platinum || 0) * 10000 + (w.gold || 0) * 100 + (w.copper || 0);
    coinBadge.textContent = totalCopper === 0 ? '0동' : formatCopper(totalCopper);
  }

  updateStatBar('statHealth', 'barHealth', 'valHealth', stats.health ?? 100);
  updateStatBar('statHunger', 'barHunger', 'valHunger', stats.hunger ?? 96);
  updateStatBar('statEnergy', 'barEnergy', 'valEnergy', stats.energy ?? 98);
  updateStatBar('statHappiness', 'barHappiness', 'valHappiness', stats.happiness ?? 85);
  updateStatBar('statWarmth', 'barWarmth', 'valWarmth', stats.warmth ?? 74);

  const airEl = document.getElementById('statAir');
  const oxygenVal = stats.oxygen ?? 100;
  const showAir = oxygenVal < 99.5 || hud.biome === 'space' || activityKind === 'swimming';
  airEl?.classList.toggle('hidden', !showAir);
  updateStatBar('statAir', 'barAir', 'valAir', oxygenVal);

  const fuelEl = document.getElementById('statFuel');
  const jetpackEquipped = Boolean(activeBh?.jetpack_equipped);
  const fuelPct =
    activeBh && activeBh.jetpack_max_fuel > 0
      ? (activeBh.jetpack_fuel / activeBh.jetpack_max_fuel) * 100
      : 0;
  fuelEl?.classList.toggle('hidden', !jetpackEquipped);
  updateStatBar('statFuel', 'barFuel', 'valFuel', fuelPct, '%');

  const deathEl = document.getElementById('statDeath');
  const isDyingOrRegen = activityKind === 'dying' || activityKind === 'regenerating';
  deathEl?.classList.toggle('hidden', !isDyingOrRegen);
  updateStatBar('statDeath', 'barDeath', 'valDeath', stats.death_bar ?? 100);

  const queueLen = Number(activeBh?.queue_len || 0);
  if (clearQueueBtn) {
    clearQueueBtn.textContent = `큐 비우기 (${queueLen})`;
    clearQueueBtn.setAttribute('data-queue-count', String(queueLen));
  }

  const isSleeping = activityKind === 'sleeping';
  if (sleepBtn) {
    sleepBtn.textContent = isSleeping ? '기상하기' : '휴식 6×';
    sleepBtn.classList.toggle('active', isSleeping);
    sleepBtn.setAttribute('aria-pressed', String(isSleeping));
    sleepBtn.setAttribute('data-active', String(isSleeping));
  }

  const isMeditating = activityKind === 'meditating';
  if (meditateBtn) {
    meditateBtn.textContent = isMeditating ? '명상 중' : '명상';
    meditateBtn.classList.toggle('active', isMeditating);
    meditateBtn.setAttribute('aria-pressed', String(isMeditating));
    meditateBtn.setAttribute('data-active', String(isMeditating));
  }

  if (scoreTagEl) {
    if (hud.custom_rules_enabled || !hud.ranked_eligible) {
      scoreTagEl.textContent = '비랭킹 · 커스텀 룰';
    } else {
      scoreTagEl.textContent = `생존 ${Number(hud.score_preview || 0).toLocaleString('ko-KR')}점`;
    }
  }

  if (selectedLabelEl) {
    const selectedSlot = (hud.inventory || []).find((s) => s.selected);
    selectedLabelEl.textContent = selectedSlot
      ? `선택 아이템: ${itemName(selectedSlot.item)} (음식은 클릭해 섭취 · 설치 모드에서 배치)`
      : '가방에서 아이템을 선택하세요 (음식은 클릭해 섭취 · 설치 모드에서 배치)';
  }

  if (progressMetaEl && hud.counters) {
    const c = hud.counters;
    const depthText = hud.depth_m < 0 ? `고도 +${Math.abs(hud.depth_m)}m` : `깊이 ${hud.depth_m}m`;
    progressMetaEl.textContent = `${depthText} · 채굴 ${c.blocks_mined} · 제작 ${c.items_crafted} · 제련 ${c.ores_smelted}`;
  }

  const rankedLocked = Boolean(hud.custom_rules_enabled || !hud.ranked_eligible);
  if (submitBtn) {
    submitBtn.disabled = rankedLocked || submittingScore;
  }
  if (submitSummary && hud.counters) {
    const c = hud.counters;
    if (rankedLocked) {
      submitSummary.textContent = '커스텀 룰 월드에서는 랭킹 등록이 비활성화됩니다. 표준 새 월드에서 랭킹에 도전할 수 있습니다.';
    } else {
      submitSummary.textContent = `예상 ${Number(hud.score_preview || 0).toLocaleString('ko-KR')}점 · ${c.days_survived}일 생존 · 채굴 ${c.blocks_mined} · 제련 ${c.ores_smelted} · 최대깊이 ${c.deepest_depth}m · 제작대 티어 ${c.bench_tier}`;
    }
  }

  renderPortraits(hud);
  updateWarpControl(hud);
  renderGearAndVehicles(hud, activeBh);
  renderInventory(hud);
  renderCraftDrawer(hud);
  renderChestModal(hud);
  renderTradeModal(hud);

  if (minimapModal && !minimapModal.classList.contains('hidden')) {
    refreshMinimapCanvas(hud);
  }
}

function forceHudSync() {
  if (!engine) return;
  try {
    const hud = JSON.parse(engine.hud_json());
    syncHud(hud);
  } catch {
    // Ignore transient JSON parse failures.
  }
}

function drainEventsAndAudio() {
  if (!engine) return;
  const cuesRaw = engine.take_sounds_json();
  if (cuesRaw && cuesRaw !== '[]') {
    try {
      audio.playCues(JSON.parse(cuesRaw));
    } catch {
      // Ignore malformed cue payloads.
    }
  }

  const eventsRaw = engine.take_events_json();
  if (eventsRaw && eventsRaw !== '[]') {
    try {
      const events = JSON.parse(eventsRaw);
      let shouldPersist = false;
      for (const ev of events) {
        const msg = formatEvent(ev);
        if (msg) showToast(msg);
        if (
          ev.kind === 'item_crafted' ||
          ev.kind === 'station_upgraded' ||
          ev.kind === 'blockhead_warped' ||
          ev.kind === 'relic_discovered'
        ) {
          shouldPersist = true;
        }
      }
      if (shouldPersist) {
        saveWorldNow();
        forceHudSync();
      }
    } catch {
      // Ignore malformed event payloads.
    }
  }
}

function saveWorldNow() {
  if (!engine) return;
  try {
    const raw = engine.save_json();
    if (raw) {
      saveWorld(slotKey, raw);
    }
  } catch {
    // Ignore transient serialization errors.
  }
}

function refreshMinimapCanvas(hudOverride = null) {
  if (!engine || !minimapCanvas) return;
  if (hudOverride) {
    latestHud = hudOverride;
  } else {
    try {
      latestHud = JSON.parse(engine.hud_json());
    } catch {
      // Keep last cached HUD snapshot if JSON parse fails.
    }
  }
  const bytes = engine.minimap_bytes();
  const parsed = parseMinimapBytes(bytes);
  if (!parsed) return;
  lastMinimapParsed = parsed;
  renderCircularMinimap(minimapCanvas, parsed, latestHud?.camera_x, latestHud?.camera_y);
  if (minimapMeta) {
    minimapMeta.textContent = `탐험률 ${parsed.exploredPct}% · 월드 ${parsed.worldW}×${parsed.worldH} · 지도를 클릭하면 해당 경도로 카메라가 이동합니다.`;
  }
}

function openMinimapModal() {
  if (!engine || !minimapModal) return;
  captureFocusBeforeModal();
  closeAllOverlayModals({ closeEngineStation: true });
  keys.clear();
  minimapModal.classList.remove('hidden');
  refreshMinimapCanvas();
  focusInsideModal(minimapModal);
}

function closeMinimapModal() {
  minimapModal?.classList.add('hidden');
  restoreFocusAfterModal();
}

function populateSelect(selectId, optionsMap) {
  const el = document.getElementById(selectId);
  if (!el) return;
  el.innerHTML = '';
  for (const [value, label] of Object.entries(optionsMap)) {
    const opt = document.createElement('option');
    opt.value = value;
    opt.textContent = label;
    el.appendChild(opt);
  }
}

function initCustomRulesControls() {
  populateSelect('ruleWorldSize', CUSTOM_RULES_OPTIONS_KO.world_size);
  populateSelect('ruleRainfall', CUSTOM_RULES_OPTIONS_KO.rainfall);
  populateSelect('ruleTemperature', CUSTOM_RULES_OPTIONS_KO.temperature);
  populateSelect('ruleOceans', CUSTOM_RULES_OPTIONS_KO.oceans);
  populateSelect('rulePlants', CUSTOM_RULES_OPTIONS_KO.density);
  populateSelect('ruleTrees', CUSTOM_RULES_OPTIONS_KO.density);
  populateSelect('ruleCaves', CUSTOM_RULES_OPTIONS_KO.density);
  populateSelect('ruleSkyIslands', CUSTOM_RULES_OPTIONS_KO.density);
  populateSelect('ruleTreasure', CUSTOM_RULES_OPTIONS_KO.density);
  populateSelect('ruleHealthMode', CUSTOM_RULES_OPTIONS_KO.health_mode);
  populateSelect('ruleHungerMode', CUSTOM_RULES_OPTIONS_KO.stat_drain);
  populateSelect('ruleHappinessMode', CUSTOM_RULES_OPTIONS_KO.stat_drain);
  populateSelect('ruleEnergyMode', CUSTOM_RULES_OPTIONS_KO.stat_drain);
  populateSelect('ruleEnvironmentMode', CUSTOM_RULES_OPTIONS_KO.stat_drain);
  populateSelect('ruleTimeSpeed', CUSTOM_RULES_OPTIONS_KO.time_speed);

  if (presetRow) {
    presetRow.innerHTML = '';
    for (const [key, preset] of Object.entries(CUSTOM_RULES_PRESETS_KO)) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'util-btn';
      btn.dataset.preset = key;
      btn.textContent = preset.label;
      btn.addEventListener('click', () => {
        fillCustomRulesForm(preset.rules);
      });
      presetRow.appendChild(btn);
    }
  }
}

function fillCustomRulesForm(rules) {
  if (!customRulesForm || !rules) return;
  const setVal = (name, val) => {
    const field = customRulesForm.elements.namedItem(name);
    if (!field) return;
    if (field instanceof HTMLInputElement && field.type === 'checkbox') {
      field.checked = Boolean(val);
    } else if ('value' in field && val !== undefined && val !== null) {
      field.value = String(val);
    }
  };
  setVal('custom_rules_enabled', rules.custom_rules_enabled);
  setVal('peaceful_creatures', rules.peaceful_creatures);
  setVal('free_trade', rules.free_trade);
  setVal('world_size', rules.world_size);
  setVal('rainfall', rules.rainfall);
  setVal('temperature', rules.temperature);
  setVal('oceans', rules.oceans);
  setVal('plants', rules.plants);
  setVal('trees', rules.trees);
  setVal('caves', rules.caves);
  setVal('sky_islands', rules.sky_islands);
  setVal('treasure', rules.treasure);
  setVal('health_mode', rules.health_mode);
  setVal('hunger_mode', rules.hunger_mode);
  setVal('happiness_mode', rules.happiness_mode);
  setVal('energy_mode', rules.energy_mode);
  setVal('environment_mode', rules.environment_mode);
  setVal('time_speed', rules.time_speed);
}

function readCustomRulesForm() {
  const getVal = (name) => {
    const field = customRulesForm?.elements.namedItem(name);
    if (!field) return undefined;
    if (field instanceof HTMLInputElement && field.type === 'checkbox') {
      return field.checked;
    }
    return field.value;
  };
  return {
    world_size: getVal('world_size') || 'standard',
    rainfall: getVal('rainfall') || 'normal',
    temperature: getVal('temperature') || 'normal',
    oceans: getVal('oceans') || 'normal',
    plants: getVal('plants') || 'normal',
    trees: getVal('trees') || 'normal',
    caves: getVal('caves') || 'normal',
    sky_islands: getVal('sky_islands') || 'normal',
    treasure: getVal('treasure') || 'normal',
    health_mode: getVal('health_mode') || 'normal',
    hunger_mode: getVal('hunger_mode') || 'normal',
    happiness_mode: getVal('happiness_mode') || 'normal',
    energy_mode: getVal('energy_mode') || 'normal',
    environment_mode: getVal('environment_mode') || 'normal',
    peaceful_creatures: Boolean(getVal('peaceful_creatures')),
    time_speed: getVal('time_speed') || 'normal',
    free_trade: Boolean(getVal('free_trade')),
    custom_rules_enabled: Boolean(getVal('custom_rules_enabled')),
  };
}

function openCustomRulesModal() {
  if (!engine || !customRulesModal) return;
  try {
    const activeRules = JSON.parse(engine.custom_rules_json());
    fillCustomRulesForm(activeRules);
  } catch {
    fillCustomRulesForm(CUSTOM_RULES_PRESETS_KO.standard.rules);
  }
  captureFocusBeforeModal();
  closeAllOverlayModals({ closeEngineStation: true });
  keys.clear();
  customRulesModal.classList.remove('hidden');
  focusInsideModal(customRulesModal);
}

function closeCustomRulesModal() {
  customRulesModal?.classList.add('hidden');
  restoreFocusAfterModal();
}

function openResetModal() {
  if (!resetModal) return;
  captureFocusBeforeModal();
  closeAllOverlayModals({ closeEngineStation: true });
  keys.clear();
  resetModal.classList.remove('hidden');
  focusInsideModal(resetModal);
}

function closeResetModal() {
  resetModal?.classList.add('hidden');
  restoreFocusAfterModal();
}

function resizeCanvas() {
  if (!canvas) return { w: 800, h: 460 };
  const rect = canvas.getBoundingClientRect();
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.max(300, Math.round(rect.width * dpr));
  const h = Math.max(200, Math.round(rect.height * dpr));
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
    if (engine) {
      engine.resize(w, h);
      engine.render_only();
    }
  }
  return { w, h };
}

const MAX_FRAME_DT = 1 / 60;

function startLoop() {
  let prev = performance.now();
  function tick(now) {
    if (document.hidden) {
      prev = now;
      requestAnimationFrame(tick);
      return;
    }
    const dt = Math.min(MAX_FRAME_DT, Math.max(0, (now - prev) / 1000));
    prev = now;

    if (engine) {
      if (!isFullModalOpen()) {
        let dx = 0;
        let dy = 0;
        if (keys.has('KeyA') || keys.has('ArrowLeft')) dx -= 1;
        if (keys.has('KeyD') || keys.has('ArrowRight')) dx += 1;
        if (keys.has('KeyW') || keys.has('ArrowUp')) dy -= 1;
        if (keys.has('KeyS') || keys.has('ArrowDown')) dy += 1;
        const jump = keys.has('Space');
        const flyUp = keys.has('KeyW') || keys.has('ArrowUp') || keys.has('Space');
        engine.step_and_render(dt, dx, dy, jump, flyUp);
        drainEventsAndAudio();

        if (now - lastHudSync > HUD_SYNC_INTERVAL_MS) {
          lastHudSync = now;
          forceHudSync();
        }
        if (now - lastAutoSave > AUTOSAVE_INTERVAL_MS) {
          lastAutoSave = now;
          saveWorldNow();
        }
      }
    }
    requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
}

async function initWasmWithRetry() {
  try {
    await initWasm();
  } catch (err) {
    const msg = String(err?.message || err || '');
    if (/fetch|network/i.test(msg)) {
      await new Promise((resolve) => setTimeout(resolve, 120));
      await initWasm();
      return;
    }
    throw err;
  }
}

async function boot() {
  initCustomRulesControls();
  loadLeaderboard();
  try {
    await initWasmWithRetry();
    const { w, h } = resizeCanvas();
    let loaded = { saveJson: null, migrated: false, legacyNotice: null, recoveredSeed: null };
    try {
      loaded = await loadWorld(slotKey);
    } catch {
      // Fall back to a fresh in-memory world if browser storage throws unexpectedly.
    }
    if (urlSeed === null && typeof loaded.recoveredSeed === 'number') {
      currentSeed = loaded.recoveredSeed >>> 0;
    }
    engine = await BlockheadsEngine.create(
      canvas,
      w,
      h,
      currentSeed,
      loaded.saveJson || null,
      null,
    );
    engine.set_reduced_motion(reducedMotionMq.matches);
    engine.render_only();

    if (backendBadge) {
      backendBadge.textContent = `wgpu · ${engine.backend_name()}`;
    }
    overlayMsg?.classList.add('hidden');
    forceHudSync();
    if (loaded.migrated && loaded.saveJson) {
      let loadedValidWorld = false;
      try {
        const bootEvents = JSON.parse(engine.take_events_json() || '[]');
        loadedValidWorld =
          Array.isArray(bootEvents) && bootEvents.some((ev) => ev?.kind === 'world_loaded');
      } catch {
        loadedValidWorld = false;
      }
      if (loadedValidWorld) {
        showToast(loaded.legacyNotice);
      } else {
        await archiveCorruptWorld(slotKey, loaded.saveJson, loaded.recoveredSeed);
        showToast(
          '손상된 기존 저장 데이터를 백업 보관함에 보존하고 v1.6 클래식 월드를 새로 시작했습니다.',
        );
      }
    } else if (loaded.legacyNotice) {
      engine.take_events_json();
      showToast(loaded.legacyNotice);
    }
    startLoop();
  } catch (err) {
    if (backendBadge) backendBadge.textContent = '초기화 실패';
    if (overlayMsg) {
      overlayMsg.textContent = `WebGPU/WebGL2 엔진을 시작할 수 없습니다: ${translateError(err)}`;
      overlayMsg.classList.remove('hidden');
    }
  }
}

reducedMotionMq.addEventListener?.('change', (ev) => {
  engine?.set_reduced_motion(Boolean(ev.matches));
});

document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    keys.clear();
    saveWorldNow();
  }
});
window.addEventListener('blur', () => {
  keys.clear();
});
window.addEventListener('pagehide', saveWorldNow);
window.addEventListener('resize', resizeCanvas);

// Canvas pointer gestures: drag-pan (>=8px) vs tap (<8px) + 2-finger pinch zoom
canvas?.addEventListener('pointerdown', (e) => {
  if (!engine) return;
  if (
    document.activeElement instanceof HTMLElement &&
    document.activeElement !== canvas &&
    document.activeElement !== document.body
  ) {
    document.activeElement.blur();
  }
  audio.unlock();
  if (e.button === 2) {
    engine.clear_queue();
    forceHudSync();
    return;
  }
  try {
    canvas.setPointerCapture(e.pointerId);
  } catch {
    // Synthetic pointer events may not support capture.
  }
  activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  if (activePointers.size === 1) {
    dragState = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      lastX: e.clientX,
      lastY: e.clientY,
      dragged: false,
    };
  } else if (activePointers.size === 2) {
    const pts = Array.from(activePointers.values());
    pinchStartDist = Math.hypot(pts[0].x - pts[1].x, pts[0].y - pts[1].y);
    if (dragState) dragState.dragged = true;
  }
});

canvas?.addEventListener('pointermove', (e) => {
  if (!engine || !activePointers.has(e.pointerId)) return;
  activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });

  if (activePointers.size === 2) {
    const pts = Array.from(activePointers.values());
    const dist = Math.hypot(pts[0].x - pts[1].x, pts[0].y - pts[1].y);
    if (pinchStartDist > 0) {
      engine.adjust_zoom((dist - pinchStartDist) * 0.004);
      engine.render_only();
    }
    pinchStartDist = dist;
    return;
  }

  if (dragState && dragState.pointerId === e.pointerId) {
    const totalTravel = Math.hypot(e.clientX - dragState.startX, e.clientY - dragState.startY);
    if (!dragState.dragged && totalTravel >= DRAG_THRESHOLD_PX) {
      dragState.dragged = true;
    }
    if (dragState.dragged) {
      const rect = canvas.getBoundingClientRect();
      const scaleX = rect.width > 0 ? canvas.width / rect.width : 1;
      const scaleY = rect.height > 0 ? canvas.height / rect.height : 1;
      const dxPx = (e.clientX - dragState.lastX) * scaleX;
      const dyPx = (e.clientY - dragState.lastY) * scaleY;
      dragState.lastX = e.clientX;
      dragState.lastY = e.clientY;
      engine.pan_camera_px(dxPx, dyPx);
      engine.render_only();
    }
  }
});

function handlePointerEnd(e) {
  activePointers.delete(e.pointerId);
  if (activePointers.size < 2) {
    pinchStartDist = 0;
  }
  if (!dragState || dragState.pointerId !== e.pointerId) return;
  const wasDragged = dragState.dragged;
  dragState = null;

  if (e.type !== 'pointerup' || wasDragged || !engine || !canvas) return;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const normX = (e.clientX - rect.left) / rect.width;
  const normY = (e.clientY - rect.top) / rect.height;

  // Center-tap opens Spawn Portal directly only when the camera is near it.
  if (
    !placeMode &&
    Math.abs(normX - 0.5) <= 0.04 &&
    Math.abs(normY - 0.5) <= 0.04
  ) {
    let hud = latestHud;
    try {
      hud = JSON.parse(engine.hud_json());
      latestHud = hud;
    } catch {
      // Fall back to last cached HUD snapshot.
    }
    if (
      Array.isArray(hud?.portal_destinations) &&
      hud.portal_destinations.length > 0 &&
      Number.isFinite(hud.camera_x) &&
      Number.isFinite(hud.camera_y) &&
      Number.isFinite(hud.world_width) &&
      hud.world_width > 0
    ) {
      const portal = hud.portal_destinations[0];
      const worldW = hud.world_width;
      const wrappedDiff = (((hud.camera_x - portal.x) % worldW) + worldW) % worldW;
      const dx = Math.min(wrappedDiff, worldW - wrappedDiff);
      const dy = Math.abs(hud.camera_y - portal.y);
      if (dx <= 6.0 && dy <= 4.5) {
        try {
          engine.open_station_at(portal.x, portal.y);
          engine.clear_queue();
          forceHudSync();
          return;
        } catch {
          engine.clear_queue();
          engine.tap_tile(portal.x, portal.y, false);
          forceHudSync();
          return;
        }
      }
    }
  }

  engine.tap_canvas(normX, normY, placeMode);
  forceHudSync();
}

canvas?.addEventListener('pointerup', handlePointerEnd);
canvas?.addEventListener('pointercancel', handlePointerEnd);
canvas?.addEventListener('contextmenu', (e) => e.preventDefault());
canvas?.addEventListener(
  'wheel',
  (e) => {
    if (!engine) return;
    e.preventDefault();
    engine.adjust_zoom(e.deltaY < 0 ? 0.14 : -0.14);
    engine.render_only();
  },
  { passive: false },
);

// Circular minimap click-to-jump
minimapCanvas?.addEventListener('click', (e) => {
  if (!engine || !lastMinimapParsed) return;
  const rect = minimapCanvas.getBoundingClientRect();
  const offsetX = e.clientX - rect.left;
  const offsetY = e.clientY - rect.top;
  const target = minimapPointToTile(minimapCanvas, lastMinimapParsed, offsetX, offsetY);
  if (!target) return;
  engine.jump_camera_to_tile(target.tx, target.ty);
  engine.render_only();
  refreshMinimapCanvas();
  showToast(`미니맵 좌표 (${target.tx}, ${target.ty})로 카메라를 이동했습니다.`);
});

minimapSnapBtn?.addEventListener('click', () => {
  if (!engine) return;
  engine.snap_camera_to_active();
  engine.render_only();
  refreshMinimapCanvas();
  showToast('활성 블록헤드 위치로 카메라를 복귀했습니다.');
});

window.addEventListener('keydown', (e) => {
  if (e.code === 'Escape') {
    if (resetModal && !resetModal.classList.contains('hidden')) {
      e.preventDefault();
      closeResetModal();
      return;
    }
    if (customRulesModal && !customRulesModal.classList.contains('hidden')) {
      e.preventDefault();
      closeCustomRulesModal();
      return;
    }
    if (minimapModal && !minimapModal.classList.contains('hidden')) {
      e.preventDefault();
      closeMinimapModal();
      return;
    }
    const stationUiOpen = Boolean(
      activeTrainCargoVehicleId !== null ||
      (chestModal && !chestModal.classList.contains('hidden')) ||
      (tradeModal && !tradeModal.classList.contains('hidden')) ||
      (craftDrawer && !craftDrawer.classList.contains('hidden')) ||
      latestHud?.active_station,
    );
    if (stationUiOpen) {
      e.preventDefault();
      if (activeTrainCargoVehicleId !== null) {
        closeChestOrTrainCargoModal();
        return;
      }
      if (engine) {
        engine.close_station();
        forceHudSync();
      }
      return;
    }
    if (engine) {
      engine.clear_queue();
      forceHudSync();
    }
    return;
  }

  const target = e.target instanceof Element ? e.target : null;
  if (
    target &&
    target.closest('button, a[href], input, select, textarea, [role="button"], [role="tab"]')
  ) {
    return;
  }

  if (isFullModalOpen()) {
    return;
  }

  if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Space'].includes(e.code)) {
    e.preventDefault();
  }
  keys.add(e.code);
});

window.addEventListener('keyup', (e) => {
  keys.delete(e.code);
});

modeActionBtn?.addEventListener('click', () => {
  audio.unlock();
  setPlaceMode(false);
});

modePlaceBtn?.addEventListener('click', () => {
  audio.unlock();
  setPlaceMode(true);
});

warpBtn?.addEventListener('click', () => {
  if (!engine) return;
  audio.unlock();
  const nextIndex = (latestHud?.blockheads?.length || 1) + 1;
  const styleSeed = (currentSeed ^ Math.imul(nextIndex, 2654435761)) >>> 0;
  try {
    engine.warp_blockhead(`블록헤드 ${nextIndex}`, styleSeed);
    showToast(`새 블록헤드 ${nextIndex}을(를) 스폰 포털에서 소환했습니다!`);
    forceHudSync();
    saveWorldNow();
  } catch (err) {
    showToast(translateError(err));
    forceHudSync();
  }
});

sleepBtn?.addEventListener('click', () => {
  if (!engine) return;
  audio.unlock();
  forceHudSync();
  const activeBh = latestHud?.blockheads?.[latestHud?.active_blockhead || 0];
  if (activeBh?.activity?.kind === 'sleeping') {
    engine.clear_queue();
    forceHudSync();
    const postKind = latestHud?.blockheads?.[latestHud?.active_blockhead || 0]?.activity?.kind;
    if (postKind !== 'sleeping') {
      showToast('휴식을 마치고 일어났습니다.');
    }
  } else {
    engine.sleep_active();
    forceHudSync();
    const actKind = latestHud?.blockheads?.[latestHud?.active_blockhead || 0]?.activity?.kind;
    if (actKind === 'sleeping') {
      showToast('휴식을 시작했습니다 (모든 블록헤드가 수면 중일 때 6배속).');
    } else {
      showToast('현재 상태에서는 휴식을 시작할 수 없습니다.');
    }
  }
});

meditateBtn?.addEventListener('click', () => {
  if (!engine) return;
  audio.unlock();
  forceHudSync();
  const activeBh = latestHud?.blockheads?.[latestHud?.active_blockhead || 0];
  if (activeBh?.activity?.kind === 'meditating') {
    engine.clear_queue();
    forceHudSync();
    const postKind = latestHud?.blockheads?.[latestHud?.active_blockhead || 0]?.activity?.kind;
    if (postKind !== 'meditating') {
      showToast('명상을 중단했습니다.');
    }
  } else {
    engine.meditate_active();
    forceHudSync();
    const actKind = latestHud?.blockheads?.[latestHud?.active_blockhead || 0]?.activity?.kind;
    if (actKind === 'meditating') {
      showToast('명상을 시작했습니다. 차분히 기다리면 보상을 얻습니다.');
    } else {
      showToast('현재 상태에서는 명상을 시작할 수 없습니다.');
    }
  }
});

minimapBtn?.addEventListener('click', () => {
  audio.unlock();
  if (minimapModal && !minimapModal.classList.contains('hidden')) {
    closeMinimapModal();
  } else {
    openMinimapModal();
  }
});

closeMinimapBtn?.addEventListener('click', closeMinimapModal);
minimapModal?.addEventListener('click', (e) => {
  if (e.target === minimapModal) closeMinimapModal();
});
customRulesModal?.addEventListener('click', (e) => {
  if (e.target === customRulesModal) closeCustomRulesModal();
});
resetModal?.addEventListener('click', (e) => {
  if (e.target === resetModal) closeResetModal();
});
chestModal?.addEventListener('click', (e) => {
  if (e.target === chestModal) {
    closeChestOrTrainCargoModal();
  }
});
tradeModal?.addEventListener('click', (e) => {
  if (e.target === tradeModal && engine) {
    engine.close_station();
    forceHudSync();
  }
});

clearQueueBtn?.addEventListener('click', () => {
  if (!engine) return;
  engine.clear_queue();
  forceHudSync();
});

closeCraftBtn?.addEventListener('click', () => {
  if (!engine) return;
  engine.close_station();
  forceHudSync();
});

closeChestBtn?.addEventListener('click', () => {
  closeChestOrTrainCargoModal();
});

closeTradeBtn?.addEventListener('click', () => {
  if (!engine) return;
  engine.close_station();
  forceHudSync();
});

tradeUpgradeBtn?.addEventListener('click', () => {
  if (!engine) return;
  try {
    const nextLv = engine.upgrade_active_station();
    showToast(`트레이드 포털이 Lv.${nextLv}(으)로 업그레이드되었습니다!`);
    saveWorldNow();
    forceHudSync();
  } catch (err) {
    showToast(translateError(err));
  }
});

zoomInBtn?.addEventListener('click', () => {
  engine?.adjust_zoom(0.18);
  engine?.render_only();
});

zoomOutBtn?.addEventListener('click', () => {
  engine?.adjust_zoom(-0.18);
  engine?.render_only();
});

soundBtn?.addEventListener('click', () => {
  const next = !audio.isEnabled();
  audio.setEnabled(next);
  soundBtn.setAttribute('aria-pressed', String(next));
  soundBtn.textContent = next ? '효과음 ON' : '효과음 OFF';
});

customRulesBtn?.addEventListener('click', () => {
  audio.unlock();
  openCustomRulesModal();
});

cancelRulesBtn?.addEventListener('click', closeCustomRulesModal);
closeRulesTopBtn?.addEventListener('click', closeCustomRulesModal);

customRulesForm?.addEventListener('submit', (e) => {
  e.preventDefault();
  if (!engine) return;
  let currentRules = CUSTOM_RULES_PRESETS_KO.standard.rules;
  try {
    currentRules = JSON.parse(engine.custom_rules_json());
  } catch {
    // Fallback to standard rules.
  }

  const nextRules = readCustomRulesForm();
  const worldGenChanged = WORLD_GEN_RULE_KEYS.some(
    (key) => nextRules[key] !== currentRules[key],
  );
  const payload = JSON.stringify(nextRules);

  try {
    if (worldGenChanged) {
      engine.new_world(currentSeed, payload);
      engine.take_events_json();
    } else {
      engine.apply_custom_rules(payload);
    }
    closeCustomRulesModal();
    forceHudSync();
    engine.render_only();
    saveWorldNow();

    const isUnranked = Boolean(latestHud?.custom_rules_enabled);
    if (worldGenChanged) {
      showToast(
        isUnranked
          ? '월드 생성 규칙을 적용해 새 월드를 생성했습니다 (비랭킹 모드).'
          : '표준 클래식 규칙으로 새 월드를 생성했습니다 (랭킹 가능).',
      );
    } else {
      showToast(
        isUnranked
          ? '커스텀 룰이 적용되었습니다. 이 월드는 비랭킹 모드로 전환됩니다.'
          : '표준 클래식 규칙이 유지됩니다 (랭킹 가능).',
      );
    }
  } catch (err) {
    showToast(translateError(err));
  }
});

newWorldBtn?.addEventListener('click', () => {
  audio.unlock();
  openResetModal();
});

cancelResetBtn?.addEventListener('click', closeResetModal);

confirmResetBtn?.addEventListener('click', async () => {
  if (!engine) return;
  const nextSeed = urlSeed !== null
    ? urlSeed
    : ((Math.floor(Math.random() * 900000) + 1000) >>> 0);
  currentSeed = nextSeed;
  await clearWorld(slotKey);
  engine.new_world(nextSeed, null);
  engine.take_events_json();
  setPlaceMode(false);
  closeResetModal();
  forceHudSync();
  engine.render_only();
  saveWorldNow();
  showToast(`새 클래식 월드가 생성되었습니다 (1일차 · 시드 #${nextSeed}).`);
});

function localizeLeaderboard(rows) {
  if (!Array.isArray(rows)) return [];
  return rows.map((row) => ({
    ...row,
    detail: localizeScoreDetail(row?.detail),
  }));
}

async function loadLeaderboard() {
  try {
    const data = await fetchJson('/api/arcade/blockheads/leaderboard?limit=10');
    renderArcadeBoard(boardBody, localizeLeaderboard(data.leaderboard));
  } catch {
    renderArcadeBoard(boardBody, [], '랭킹을 불러오지 못했습니다.');
  }
}

refreshBtn?.addEventListener('click', loadLeaderboard);

submitForm?.addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!latestHud?.counters) return;
  if (latestHud.custom_rules_enabled || !latestHud.ranked_eligible) {
    if (submitStatus) {
      submitStatus.textContent = '커스텀 룰 월드에서는 랭킹 등록이 비활성화됩니다.';
    }
    return;
  }
  const nickname = (nickInput?.value || '').trim();
  if (!nickname) return;

  writeStorage('archive_nick', nickname);
  submittingScore = true;
  if (submitBtn) submitBtn.disabled = true;
  if (submitStatus) submitStatus.textContent = '서버에서 생존 기록 검증 중...';

  try {
    const c = latestHud.counters;
    const data = await fetchJson('/api/arcade/blockheads/scores', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        nickname,
        daysSurvived: c.days_survived,
        blocksMined: c.blocks_mined,
        oresSmelted: c.ores_smelted,
        itemsCrafted: c.items_crafted,
        deepestDepth: c.deepest_depth,
        mobsDefeated: c.mobs_defeated,
        benchTier: c.bench_tier,
        customRulesEnabled: Boolean(latestHud.custom_rules_enabled),
      }),
    });
    renderArcadeBoard(boardBody, localizeLeaderboard(data.leaderboard));
    if (submitStatus) {
      submitStatus.textContent = `등록 완료 · ${data.entry.rank}위 (${Number(data.entry.score).toLocaleString('ko-KR')}점)`;
    }
  } catch (err) {
    if (submitStatus) submitStatus.textContent = `등록 실패: ${translateError(err)}`;
  } finally {
    submittingScore = false;
    if (submitBtn) {
      submitBtn.disabled = Boolean(latestHud?.custom_rules_enabled || !latestHud?.ranked_eligible);
    }
  }
});

boot();
