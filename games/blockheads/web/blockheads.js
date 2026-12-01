import {
  createSimpleSynth,
  fetchJson,
  readStorage,
  removeStorage,
  renderArcadeBoard,
  writeStorage,
} from '/shared/archive.js';
import initWasm, { BlockheadsEngine } from '/games/blockheads/pkg/game_blockheads_wasm.js';

const SAVE_KEY = 'blockheads_classic_save_v1';

const canvas = document.getElementById('bhCanvas');
const overlayMsg = document.getElementById('bhOverlayMsg');
const timeMetaEl = document.getElementById('bhTimeMeta');
const backendBadge = document.getElementById('bhBackendBadge');
const toastEl = document.getElementById('bhToast');
const scoreTagEl = document.getElementById('bhScoreTag');
const selectedLabelEl = document.getElementById('bhSelectedLabel');
const progressMetaEl = document.getElementById('bhProgressMeta');

const modeActionBtn = document.getElementById('bhModeAction');
const modePlaceBtn = document.getElementById('bhModePlace');
const sleepBtn = document.getElementById('bhSleepBtn');
const clearQueueBtn = document.getElementById('bhClearQueueBtn');
const zoomInBtn = document.getElementById('bhZoomInBtn');
const zoomOutBtn = document.getElementById('bhZoomOutBtn');
const soundBtn = document.getElementById('bhSoundBtn');
const newWorldBtn = document.getElementById('bhNewWorldBtn');

const craftDrawer = document.getElementById('bhCraftDrawer');
const craftTitle = document.getElementById('bhCraftTitle');
const closeCraftBtn = document.getElementById('bhCloseCraftBtn');
const recipeList = document.getElementById('bhRecipeList');
const inventoryList = document.getElementById('bhInventoryList');

const submitForm = document.getElementById('bhSubmitForm');
const nickInput = document.getElementById('bhNickInput');
const submitBtn = document.getElementById('bhSubmitBtn');
const submitSummary = document.getElementById('bhSubmitSummary');
const submitStatus = document.getElementById('bhSubmitStatus');
const boardBody = document.getElementById('bhBoardBody');
const refreshBtn = document.getElementById('bhRefreshBtn');

const synth = createSimpleSynth();
if (nickInput) {
  nickInput.value = readStorage('archive_nick', '');
}

let engine = null;
let placeMode = false;
let latestHud = null;
let lastHudSync = 0;
let lastAutoSave = 0;
let lastInvSignature = '';
let lastCraftSignature = '';
const keys = new Set();

function setPlaceMode(next) {
  placeMode = Boolean(next);
  modeActionBtn?.classList.toggle('active', !placeMode);
  modePlaceBtn?.classList.toggle('active', placeMode);
}

function playSoundCues(cues) {
  for (const cue of cues) {
    switch (cue) {
      case 'mine_wood':
        synth.tone(190, 0.05, 'triangle', 0.06, 130);
        break;
      case 'mine_stone':
        synth.tone(420, 0.045, 'square', 0.045, 290);
        break;
      case 'break':
        synth.tone(280, 0.07, 'triangle', 0.075, 480);
        break;
      case 'place':
        synth.tone(240, 0.06, 'sine', 0.07, 340);
        break;
      case 'craft':
        synth.tone(523, 0.08, 'triangle', 0.08, 659, 0);
        synth.tone(784, 0.12, 'triangle', 0.08, 1046, 0.08);
        break;
      case 'eat':
        synth.tone(360, 0.06, 'sine', 0.07, 520, 0);
        synth.tone(440, 0.07, 'sine', 0.07, 620, 0.08);
        break;
      case 'sleep':
        synth.tone(330, 0.18, 'sine', 0.06, 262, 0);
        synth.tone(262, 0.22, 'sine', 0.06, 220, 0.16);
        break;
      case 'hit_mob':
        synth.tone(210, 0.07, 'sawtooth', 0.07, 95);
        break;
      case 'hurt':
        synth.tone(180, 0.16, 'sawtooth', 0.09, 80);
        break;
      default:
        break;
    }
  }
}

function updateStatBar(barId, valId, val) {
  const clamped = Math.max(0, Math.min(100, Math.round(val || 0)));
  const bar = document.getElementById(barId);
  const label = document.getElementById(valId);
  if (bar) bar.style.width = `${clamped}%`;
  if (label) label.textContent = String(clamped);
}

function syncHud(hud) {
  latestHud = hud;
  if (timeMetaEl) {
    const coat = hud.hasFurCoat ? ' · 모피외투' : '';
    timeMetaEl.textContent = `${hud.day}일차 · ${hud.timeLabel} · ${hud.biome}${coat}`;
  }
  updateStatBar('barHealth', 'valHealth', hud.health);
  updateStatBar('barHunger', 'valHunger', hud.hunger);
  updateStatBar('barEnergy', 'valEnergy', hud.energy);
  updateStatBar('barHappiness', 'valHappiness', hud.happiness);
  updateStatBar('barWarmth', 'valWarmth', hud.warmth);

  if (clearQueueBtn) {
    clearQueueBtn.textContent = `큐 비우기 (${hud.queueLen || 0})`;
  }
  if (sleepBtn) {
    sleepBtn.textContent = hud.sleeping ? '기상하기' : '휴식 6×';
  }
  if (scoreTagEl) {
    scoreTagEl.textContent = `생존 ${Number(hud.scorePreview || 0).toLocaleString('ko-KR')}점`;
  }
  if (toastEl && hud.toast) {
    toastEl.textContent = hud.toast;
  }
  if (selectedLabelEl) {
    selectedLabelEl.textContent = hud.selectedItemName
      ? `선택 아이템: ${hud.selectedItemName} (음식은 클릭해 바로 섭취)`
      : '가방에서 아이템을 선택하세요 (음식은 클릭해 바로 섭취)';
  }
  if (progressMetaEl && hud.counters) {
    const c = hud.counters;
    progressMetaEl.textContent = `깊이 ${Math.max(0, hud.depthM || 0)}m · 채굴 ${c.blocksMined} · 제작 ${c.itemsCrafted} · 제련 ${c.oresSmelted}`;
  }
  if (submitSummary && hud.counters) {
    const c = hud.counters;
    submitSummary.textContent = `예상 ${Number(hud.scorePreview || 0).toLocaleString('ko-KR')}점 · ${c.daysSurvived}일 생존 · 채굴 ${c.blocksMined} · 제련 ${c.oresSmelted} · 최대깊이 ${c.deepestDepth}m`;
  }

  // Render Inventory only when contents or selection changed
  const invSig = JSON.stringify(hud.inventory || []);
  if (invSig !== lastInvSignature && inventoryList) {
    lastInvSignature = invSig;
    inventoryList.innerHTML = '';
    for (const slot of hud.inventory || []) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `bh-inv-slot${slot.selected ? ' active' : ''}${slot.edible ? ' edible' : ''}`;
      btn.innerHTML = `<span class="bh-inv-name">${slot.name}</span><span class="bh-inv-qty">×${slot.qty}</span>`;
      btn.addEventListener('click', () => {
        if (!engine) return;
        engine.select_item(slot.itemId);
        if (slot.placeable) setPlaceMode(true);
        forceHudSync();
      });
      inventoryList.appendChild(btn);
    }
  }

  // Render Crafting Drawer only when open station or recipe craftability changed
  const craftSig = `${hud.activeStation || ''}:${JSON.stringify(hud.recipes || [])}`;
  if (craftSig !== lastCraftSignature && craftDrawer && recipeList) {
    lastCraftSignature = craftSig;
    if (!hud.activeStation) {
      craftDrawer.classList.add('hidden');
    } else {
      craftDrawer.classList.remove('hidden');
      if (craftTitle) craftTitle.textContent = `${hud.activeStationName || '제작대'} 제작`;
      recipeList.innerHTML = '';
      for (const r of hud.recipes || []) {
        const card = document.createElement('div');
        card.className = 'bh-recipe-card';
        const ingText = r.inputs.map((i) => `${i.name} ${i.have}/${i.required}`).join(' · ');
        card.innerHTML = `
          <div class="bh-recipe-info">
            <strong>${r.outputName}${r.outputQty > 1 ? ` ×${r.outputQty}` : ''}</strong>
            <span class="bh-recipe-ing">${ingText}</span>
          </div>
        `;
        const craftBtn = document.createElement('button');
        craftBtn.type = 'button';
        craftBtn.className = 'util-btn bh-craft-btn';
        craftBtn.textContent = '제작';
        craftBtn.disabled = !r.canCraft;
        craftBtn.addEventListener('click', () => {
          if (!engine) return;
          engine.craft(r.id);
          forceHudSync();
        });
        card.appendChild(craftBtn);
        recipeList.appendChild(card);
      }
    }
  }
}

function forceHudSync() {
  if (!engine) return;
  try {
    const hud = JSON.parse(engine.hud_json());
    syncHud(hud);
  } catch {
    // ignore transient JSON parse failure
  }
}

function saveWorldNow() {
  if (!engine) return;
  const raw = engine.save_json();
  if (raw) writeStorage(SAVE_KEY, raw);
}

function resizeCanvas() {
  if (!canvas) return { w: 800, h: 500 };
  const rect = canvas.getBoundingClientRect();
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.max(320, Math.round(rect.width * dpr));
  const h = Math.max(220, Math.round(rect.height * dpr));
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
    if (engine) engine.resize(w, h);
  }
  return { w, h };
}

async function boot() {
  loadLeaderboard();
  try {
    await initWasm();
    const { w, h } = resizeCanvas();
    const saved = readStorage(SAVE_KEY, '');
    const seed = Math.floor(Math.random() * 900000) + 1000;
    engine = await BlockheadsEngine.create(canvas, w, h, seed, saved || null);
    if (backendBadge) {
      backendBadge.textContent = `wgpu · ${engine.backend_name()}`;
    }
    overlayMsg?.classList.add('hidden');
    forceHudSync();
    startLoop();
  } catch (err) {
    if (backendBadge) backendBadge.textContent = '초기화 실패';
    if (overlayMsg) {
      overlayMsg.textContent = `WebGPU/WebGL2 엔진을 시작할 수 없습니다: ${err?.message || err}`;
      overlayMsg.classList.remove('hidden');
    }
  }
}

function startLoop() {
  let prev = performance.now();
  function tick(now) {
    const dt = Math.min(0.05, (now - prev) / 1000);
    prev = now;
    if (engine) {
      let dx = 0;
      let dy = 0;
      if (keys.has('KeyA') || keys.has('ArrowLeft')) dx -= 1;
      if (keys.has('KeyD') || keys.has('ArrowRight')) dx += 1;
      if (keys.has('KeyW') || keys.has('ArrowUp')) dy -= 1;
      if (keys.has('KeyS') || keys.has('ArrowDown')) dy += 1;
      const jump = keys.has('Space');
      engine.step_and_render(dt, dx, dy, jump);

      const cuesRaw = engine.take_sounds_json();
      if (cuesRaw && cuesRaw !== '[]') {
        try {
          playSoundCues(JSON.parse(cuesRaw));
        } catch {
          // ignore
        }
      }

      if (now - lastHudSync > 180) {
        lastHudSync = now;
        forceHudSync();
      }
      if (now - lastAutoSave > 8000) {
        lastAutoSave = now;
        saveWorldNow();
      }
    }
    requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
}

// Canvas click/tap -> Classic Blockheads Action Queue
canvas?.addEventListener('pointerdown', (e) => {
  if (!engine) return;
  if (e.button === 2) {
    engine.clear_queue();
    forceHudSync();
    return;
  }
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const normX = (e.clientX - rect.left) / rect.width;
  const normY = (e.clientY - rect.top) / rect.height;
  engine.tap_canvas(normX, normY, placeMode);
  forceHudSync();
});
canvas?.addEventListener('contextmenu', (e) => e.preventDefault());
canvas?.addEventListener('wheel', (e) => {
  if (!engine) return;
  e.preventDefault();
  engine.adjust_zoom(e.deltaY < 0 ? 0.14 : -0.14);
}, { passive: false });

window.addEventListener('resize', resizeCanvas);
window.addEventListener('pagehide', saveWorldNow);

window.addEventListener('keydown', (e) => {
  if (e.target instanceof HTMLInputElement) return;
  if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Space'].includes(e.code)) {
    e.preventDefault();
  }
  if (e.code === 'Escape' && engine) {
    engine.clear_queue();
    engine.close_station();
    forceHudSync();
    return;
  }
  keys.add(e.code);
});
window.addEventListener('keyup', (e) => {
  keys.delete(e.code);
});

modeActionBtn?.addEventListener('click', () => setPlaceMode(false));
modePlaceBtn?.addEventListener('click', () => setPlaceMode(true));
sleepBtn?.addEventListener('click', () => {
  if (!engine) return;
  if (latestHud?.sleeping) engine.clear_queue();
  else engine.sleep_now();
  forceHudSync();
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
zoomInBtn?.addEventListener('click', () => engine?.adjust_zoom(0.18));
zoomOutBtn?.addEventListener('click', () => engine?.adjust_zoom(-0.18));
soundBtn?.addEventListener('click', () => {
  const next = !synth.isEnabled();
  synth.setEnabled(next);
  soundBtn.setAttribute('aria-pressed', String(next));
  soundBtn.textContent = next ? '소리 ON' : '소리 OFF';
});
newWorldBtn?.addEventListener('click', () => {
  if (!engine) return;
  removeStorage(SAVE_KEY);
  const seed = Math.floor(Math.random() * 900000) + 1000;
  engine.new_world(seed);
  setPlaceMode(false);
  forceHudSync();
  saveWorldNow();
});

async function loadLeaderboard() {
  try {
    const data = await fetchJson('/api/arcade/blockheads/leaderboard?limit=10');
    renderArcadeBoard(boardBody, data.leaderboard);
  } catch {
    renderArcadeBoard(boardBody, [], '랭킹을 불러오지 못했습니다.');
  }
}

refreshBtn?.addEventListener('click', loadLeaderboard);

submitForm?.addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!latestHud?.counters) return;
  const nickname = (nickInput?.value || '').trim();
  if (!nickname) return;
  writeStorage('archive_nick', nickname);
  if (submitBtn) submitBtn.disabled = true;
  if (submitStatus) submitStatus.textContent = '서버에서 생존 기록 검증 중...';

  try {
    const c = latestHud.counters;
    const data = await fetchJson('/api/arcade/blockheads/scores', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        nickname,
        daysSurvived: c.daysSurvived,
        blocksMined: c.blocksMined,
        oresSmelted: c.oresSmelted,
        itemsCrafted: c.itemsCrafted,
        deepestDepth: c.deepestDepth,
        mobsDefeated: c.mobsDefeated,
        benchTier: c.benchTier,
      }),
    });
    renderArcadeBoard(boardBody, data.leaderboard);
    if (submitStatus) {
      submitStatus.textContent = `등록 완료! ${data.entry.rank}위 (${Number(data.entry.score).toLocaleString('ko-KR')}점)`;
    }
  } catch (err) {
    if (submitStatus) submitStatus.textContent = `등록 실패: ${err.message}`;
  } finally {
    if (submitBtn) submitBtn.disabled = false;
  }
});

boot();
