import {
  createSimpleSynth,
  fetchJson,
  readStorage,
  renderArcadeBoard,
  writeStorage,
} from '/shared/archive.js';

const GRID_W = 21;
const GRID_H = 21;
const TILE = 20;

// #: wall, .: dot, o: power pellet, =: ghost house door, space: open
const BASE_MAP = [
  '#####################',
  '#.........#.........#',
  '#o###.###.#.###.###o#',
  '#...................#',
  '#.##.#.#######.#.##.#',
  '#....#....#....#....#',
  '####.#### # ####.####',
  '   #.#         #.#   ',
  '####.# ###=### #.####',
  '    .  #     #  .    ',
  '####.# ####### #.####',
  '   #.#         #.#   ',
  '####.# ####### #.####',
  '#.........#.........#',
  '#.##.###..#..###.##.#',
  '#o.#.............#.o#',
  '##.#.#.#######.#.#.##',
  '#....#....#....#....#',
  '#.#######.#.#######.#',
  '#...................#',
  '#####################',
];

const DIRS = {
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
  up: { x: 0, y: -1 },
  down: { x: 0, y: 1 },
};
const DIR_LIST = [DIRS.up, DIRS.left, DIRS.down, DIRS.right];

const canvas = document.getElementById('mazeCanvas');
const ctx = canvas?.getContext?.('2d') || null;
const hudEl = document.getElementById('mazeHud');
const statusEl = document.getElementById('mazeStatus');
const startBtn = document.getElementById('mazeStartBtn');
const restartBtn = document.getElementById('mazeRestartBtn');
const soundBtn = document.getElementById('mazeSoundBtn');
const submitBox = document.getElementById('mazeSubmitBox');
const submitSummary = document.getElementById('mazeSubmitSummary');
const submitForm = document.getElementById('mazeSubmitForm');
const nickInput = document.getElementById('mazeNickInput');
const submitBtn = document.getElementById('mazeSubmitBtn');
const submitStatus = document.getElementById('mazeSubmitStatus');
const boardBody = document.getElementById('mazeBoardBody');
const refreshBtn = document.getElementById('mazeRefreshBtn');

const synth = createSimpleSynth();
if (nickInput) {
  nickInput.value = readStorage('archive_nick', '');
}

const state = {
  mode: 'ready', // ready | playing | dying | stage_clear | gameover
  stage: 1,
  lives: 3,
  score: 0,
  dotsTotal: 0,
  pelletsTotal: 0,
  ghostsTotal: 0,
  fruitsTotal: 0,
  stageDotsRemaining: 0,
  stageDotsEaten: 0,
  grid: [],
  player: { x: 10, y: 15, dir: DIRS.left, nextDir: DIRS.left, mouth: 0 },
  ghosts: [],
  frightTimer: 0,
  frightCombo: 0,
  waveTimer: 0,
  phaseTimer: 0,
  fruit: null,
  fruitSpawnedCount: 0,
  floatingTexts: [],
  wakaToggle: false,
  submitted: false,
};

function resetStageMap() {
  state.grid = BASE_MAP.map((row) => row.split(''));
  state.stageDotsRemaining = 0;
  state.stageDotsEaten = 0;
  state.fruit = null;
  state.fruitSpawnedCount = 0;
  for (let y = 0; y < GRID_H; y += 1) {
    for (let x = 0; x < GRID_W; x += 1) {
      if (state.grid[y][x] === '.' || state.grid[y][x] === 'o') {
        state.stageDotsRemaining += 1;
      }
    }
  }
}

function resetActors() {
  state.player = { x: 10, y: 15, dir: DIRS.left, nextDir: DIRS.left, mouth: 0 };
  state.frightTimer = 0;
  state.frightCombo = 0;
  state.waveTimer = 0;
  state.ghosts = [
    {
      name: 'blinky',
      color: '#ef4444',
      x: 10,
      y: 7,
      dir: DIRS.left,
      scatter: { x: 19, y: 1 },
      state: 'normal',
      releaseDelay: 0,
    },
    {
      name: 'pinky',
      color: '#f472b6',
      x: 10,
      y: 9,
      dir: DIRS.up,
      scatter: { x: 1, y: 1 },
      state: 'house',
      releaseDelay: 1.5,
    },
    {
      name: 'inky',
      color: '#38bdf8',
      x: 9,
      y: 9,
      dir: DIRS.up,
      scatter: { x: 19, y: 19 },
      state: 'house',
      releaseDelay: 4.0,
    },
    {
      name: 'clyde',
      color: '#fb923c',
      x: 11,
      y: 9,
      dir: DIRS.up,
      scatter: { x: 1, y: 19 },
      state: 'house',
      releaseDelay: 7.0,
    },
  ];
}

function startNewGame() {
  state.stage = 1;
  state.lives = 3;
  state.score = 0;
  state.dotsTotal = 0;
  state.pelletsTotal = 0;
  state.ghostsTotal = 0;
  state.fruitsTotal = 0;
  state.floatingTexts = [];
  state.submitted = false;
  resetStageMap();
  resetActors();
  state.mode = 'playing';
  submitBox?.classList.add('hidden');
  if (submitStatus) submitStatus.textContent = '';
  if (startBtn) startBtn.textContent = '플레이 중 (방향키 / D-패드)';
  if (statusEl) statusEl.textContent = '모든 닷을 먹고 스테이지를 클리어하세요!';
  synth.tone(523, 0.09, 'square', 0.08, 659, 0);
  synth.tone(659, 0.09, 'square', 0.08, 784, 0.1);
  synth.tone(784, 0.16, 'square', 0.08, 1046, 0.2);
  updateHud();
}

function tileAt(x, y) {
  if (y < 0 || y >= GRID_H) return '#';
  const wx = ((x % GRID_W) + GRID_W) % GRID_W;
  return state.grid[y][wx];
}

function isWalkable(x, y, allowDoor = false) {
  const ch = tileAt(x, y);
  if (ch === '#') return false;
  if (ch === '=' && !allowDoor) return false;
  return true;
}

function recomputeServerPreviewScore() {
  return (
    state.dotsTotal * 10 +
    state.pelletsTotal * 50 +
    state.ghostsTotal * 400 +
    state.fruitsTotal * 300 +
    (state.stage - 1) * 500
  );
}

function updateHud() {
  const hearts = '♥'.repeat(Math.max(0, state.lives)) || '0';
  if (hudEl) {
    hudEl.textContent = `STAGE ${state.stage} · ${state.score.toLocaleString('ko-KR')}점 · ${hearts}`;
  }
}

function addFloatText(x, y, text, color = '#fde68a') {
  state.floatingTexts.push({ x, y, text, color, life: 0.95 });
}

function moveEntityOnGrid(entity, speed, dt, allowDoor, chooseDirFn) {
  let remaining = speed * dt;
  let guard = 0;
  while (remaining > 0 && guard < 4) {
    guard += 1;
    const cx = Math.round(entity.x);
    const cy = Math.round(entity.y);
    const distToCenter = Math.abs(entity.x - cx) + Math.abs(entity.y - cy);

    if (distToCenter < 0.06) {
      entity.x = cx;
      entity.y = cy;
      chooseDirFn(cx, cy);
      if (!isWalkable(cx + entity.dir.x, cy + entity.dir.y, allowDoor)) {
        break;
      }
    }

    const nextTargetX = entity.dir.x > 0 ? Math.floor(entity.x) + 1 : entity.dir.x < 0 ? Math.ceil(entity.x) - 1 : entity.x;
    const nextTargetY = entity.dir.y > 0 ? Math.floor(entity.y) + 1 : entity.dir.y < 0 ? Math.ceil(entity.y) - 1 : entity.y;
    const distStep =
      entity.dir.x !== 0
        ? Math.abs(nextTargetX - entity.x)
        : entity.dir.y !== 0
          ? Math.abs(nextTargetY - entity.y)
          : 0;
    const step = distStep > 0.0001 ? Math.min(remaining, distStep) : remaining;
    entity.x += entity.dir.x * step;
    entity.y += entity.dir.y * step;
    remaining -= step;

    // Classic horizontal tunnel wrap
    if (entity.x < -0.45) entity.x += GRID_W;
    if (entity.x >= GRID_W - 0.55) entity.x -= GRID_W;
  }
}

function pickGhostDirection(g, cx, cy) {
  const isScatter = (state.waveTimer % 27) < 7;
  const reverse = { x: -g.dir.x, y: -g.dir.y };
  const allowDoor = g.state === 'eaten' || g.state === 'exiting';

  let target = g.scatter;
  if (g.state === 'eaten') {
    target = { x: 10, y: 9 };
  } else if (g.state === 'exiting') {
    target = { x: 10, y: 7 };
  } else if (!isScatter && g.state === 'normal') {
    const p = state.player;
    if (g.name === 'blinky') {
      target = { x: Math.round(p.x), y: Math.round(p.y) };
    } else if (g.name === 'pinky') {
      target = { x: Math.round(p.x + p.dir.x * 4), y: Math.round(p.y + p.dir.y * 4) };
    } else if (g.name === 'inky') {
      const blinky = state.ghosts[0];
      const pivotX = p.x + p.dir.x * 2;
      const pivotY = p.y + p.dir.y * 2;
      target = {
        x: Math.round(pivotX * 2 - blinky.x),
        y: Math.round(pivotY * 2 - blinky.y),
      };
    } else {
      const d = Math.hypot(p.x - cx, p.y - cy);
      target = d > 6 ? { x: Math.round(p.x), y: Math.round(p.y) } : g.scatter;
    }
  }

  const candidates = DIR_LIST.filter((d) => {
    if (d.x === reverse.x && d.y === reverse.y) return false;
    return isWalkable(cx + d.x, cy + d.y, allowDoor);
  });

  if (candidates.length === 0) {
    if (isWalkable(cx + reverse.x, cy + reverse.y, allowDoor)) {
      g.dir = reverse;
    }
    return;
  }

  if (g.state === 'frightened') {
    g.dir = candidates[Math.floor(Math.random() * candidates.length)];
    return;
  }

  let best = candidates[0];
  let bestDist = Infinity;
  for (const d of candidates) {
    const nx = cx + d.x;
    const ny = cy + d.y;
    const dist = (nx - target.x) ** 2 + (ny - target.y) ** 2;
    if (dist < bestDist) {
      bestDist = dist;
      best = d;
    }
  }
  g.dir = best;
}

function update(dt) {
  for (const ft of state.floatingTexts) {
    ft.life -= dt;
    ft.y -= dt * 16;
  }
  state.floatingTexts = state.floatingTexts.filter((f) => f.life > 0);

  if (state.mode === 'dying') {
    state.phaseTimer -= dt;
    if (state.phaseTimer <= 0) {
      if (state.lives <= 0) {
        enterGameOver();
      } else {
        resetActors();
        state.mode = 'playing';
      }
    }
    return;
  }

  if (state.mode === 'stage_clear') {
    state.phaseTimer -= dt;
    if (state.phaseTimer <= 0) {
      state.stage += 1;
      state.score = recomputeServerPreviewScore();
      resetStageMap();
      resetActors();
      state.mode = 'playing';
      if (statusEl) statusEl.textContent = `STAGE ${state.stage} 시작! 유령이 더 빨라졌습니다.`;
      updateHud();
    }
    return;
  }

  if (state.mode !== 'playing') return;

  state.waveTimer += dt;
  const p = state.player;
  p.mouth += dt * 11;

  if (state.frightTimer > 0) {
    state.frightTimer -= dt;
    if (state.frightTimer <= 0) {
      for (const g of state.ghosts) {
        if (g.state === 'frightened') g.state = 'normal';
      }
    }
  }

  // Immediate reversal allowed anywhere on corridor
  if (p.nextDir.x === -p.dir.x && p.nextDir.y === -p.dir.y) {
    p.dir = p.nextDir;
  }

  const playerSpeed = Math.min(6.4, 5.1 + (state.stage - 1) * 0.2);
  moveEntityOnGrid(p, playerSpeed, dt, false, (cx, cy) => {
    if (isWalkable(cx + p.nextDir.x, cy + p.nextDir.y, false)) {
      p.dir = p.nextDir;
    }
  });

  // Eat dots & power pellets
  const gx = ((Math.round(p.x) % GRID_W) + GRID_W) % GRID_W;
  const gy = Math.round(p.y);
  const cell = state.grid[gy]?.[gx];
  if (cell === '.' || cell === 'o') {
    state.grid[gy][gx] = ' ';
    state.stageDotsRemaining -= 1;
    state.stageDotsEaten += 1;
    if (cell === '.') {
      state.dotsTotal += 1;
      state.wakaToggle = !state.wakaToggle;
      synth.tone(state.wakaToggle ? 310 : 250, 0.045, 'triangle', 0.055);
    } else {
      state.pelletsTotal += 1;
      state.frightTimer = Math.max(3.2, 7.2 - (state.stage - 1) * 0.65);
      state.frightCombo = 0;
      for (const g of state.ghosts) {
        if (g.state === 'normal') {
          g.state = 'frightened';
          g.dir = { x: -g.dir.x, y: -g.dir.y };
        }
      }
      synth.tone(440, 0.14, 'square', 0.09, 880);
    }
    state.score = recomputeServerPreviewScore();
    updateHud();

    // Spawn bonus fruit at 45 and 115 dots
    if (
      (state.stageDotsEaten === 45 && state.fruitSpawnedCount === 0) ||
      (state.stageDotsEaten === 115 && state.fruitSpawnedCount === 1)
    ) {
      state.fruitSpawnedCount += 1;
      state.fruit = { x: 10, y: 11, timer: 11.0 };
    }

    if (state.stageDotsRemaining <= 0) {
      state.mode = 'stage_clear';
      state.phaseTimer = 1.6;
      if (statusEl) statusEl.textContent = `STAGE ${state.stage} 클리어! (+500 보너스)`;
      synth.tone(523, 0.1, 'square', 0.09, 659, 0);
      synth.tone(659, 0.1, 'square', 0.09, 784, 0.11);
      synth.tone(784, 0.22, 'square', 0.09, 1046, 0.22);
      return;
    }
  }

  // Bonus fruit pickup
  if (state.fruit) {
    state.fruit.timer -= dt;
    if (Math.hypot(p.x - state.fruit.x, p.y - state.fruit.y) < 0.75) {
      state.fruitsTotal += 1;
      state.score = recomputeServerPreviewScore();
      addFloatText(state.fruit.x * TILE + 10, state.fruit.y * TILE + 10, '+300', '#34d399');
      synth.tone(660, 0.08, 'sine', 0.09, 990);
      state.fruit = null;
      updateHud();
    } else if (state.fruit.timer <= 0) {
      state.fruit = null;
    }
  }

  // Update ghosts
  const baseGhostSpeed = Math.min(5.9, 4.2 + (state.stage - 1) * 0.26);
  for (const g of state.ghosts) {
    if (g.state === 'house') {
      g.releaseDelay -= dt;
      if (g.releaseDelay <= 0) {
        g.state = 'exiting';
        g.x = 10;
        g.y = 9;
        g.dir = DIRS.up;
      }
      continue;
    }

    const speed =
      g.state === 'eaten'
        ? 7.8
        : g.state === 'frightened'
          ? baseGhostSpeed * 0.62
          : baseGhostSpeed;

    moveEntityOnGrid(g, speed, dt, g.state === 'eaten' || g.state === 'exiting', (cx, cy) => {
      if (g.state === 'exiting' && cx === 10 && cy === 7) {
        g.state = state.frightTimer > 0 ? 'frightened' : 'normal';
      } else if (g.state === 'eaten' && cx === 10 && cy === 9) {
        g.state = 'exiting';
      }
      pickGhostDirection(g, cx, cy);
    });

    // Collision check with player
    const dist = Math.hypot(g.x - p.x, g.y - p.y);
    if (dist < 0.62) {
      if (g.state === 'frightened') {
        g.state = 'eaten';
        state.ghostsTotal += 1;
        state.frightCombo += 1;
        state.score = recomputeServerPreviewScore();
        addFloatText(g.x * TILE + 10, g.y * TILE + 10, `+${400}`, '#38bdf8');
        synth.tone(520, 0.14, 'square', 0.09, 1180);
        updateHud();
      } else if (g.state === 'normal') {
        state.lives -= 1;
        state.mode = 'dying';
        state.phaseTimer = 1.05;
        synth.tone(420, 0.28, 'sawtooth', 0.08, 110);
        updateHud();
        return;
      }
    }
  }
}

function enterGameOver() {
  state.mode = 'gameover';
  state.score = recomputeServerPreviewScore();
  updateHud();
  if (startBtn) startBtn.textContent = '다시 도전하기 [SPACE]';
  if (statusEl) statusEl.textContent = `게임 종료 · 최종 ${state.score.toLocaleString('ko-KR')}점`;
  if (submitSummary) {
    submitSummary.textContent = `점수 ${state.score.toLocaleString('ko-KR')}점 · 스테이지 ${state.stage} · 닷 ${state.dotsTotal} · 유령 ${state.ghostsTotal}`;
  }
  submitBox?.classList.remove('hidden');
}

function render() {
  if (!ctx) return;
  ctx.fillStyle = '#0f172a';
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  const flashWall = state.mode === 'stage_clear' && Math.floor(performance.now() / 160) % 2 === 0;

  // Draw maze tiles
  for (let y = 0; y < GRID_H; y += 1) {
    for (let x = 0; x < GRID_W; x += 1) {
      const ch = state.grid[y]?.[x];
      const px = x * TILE;
      const py = y * TILE;
      if (ch === '#') {
        ctx.fillStyle = flashWall ? '#e2e8f0' : '#1d4ed8';
        ctx.fillRect(px + 2, py + 2, TILE - 4, TILE - 4);
        ctx.fillStyle = flashWall ? '#ffffff' : '#3b82f6';
        ctx.fillRect(px + 3, py + 3, TILE - 6, 3);
      } else if (ch === '=') {
        ctx.fillStyle = '#f472b6';
        ctx.fillRect(px + 1, py + 8, TILE - 2, 4);
      } else if (ch === '.') {
        ctx.fillStyle = '#fde68a';
        ctx.fillRect(px + 8, py + 8, 4, 4);
      } else if (ch === 'o') {
        const pulse = 5 + Math.sin(performance.now() / 130) * 1.4;
        ctx.fillStyle = '#fef08a';
        ctx.beginPath();
        ctx.arc(px + 10, py + 10, pulse, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }

  // Bonus fruit (golden choco-cherry)
  if (state.fruit) {
    const fx = state.fruit.x * TILE + 10;
    const fy = state.fruit.y * TILE + 10;
    ctx.fillStyle = '#dc2626';
    ctx.beginPath();
    ctx.arc(fx - 3, fy + 2, 5, 0, Math.PI * 2);
    ctx.arc(fx + 3, fy + 3, 5, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = '#4ade80';
    ctx.fillRect(fx - 1, fy - 7, 3, 6);
  }

  // Player
  const p = state.player;
  const px = p.x * TILE + TILE / 2;
  const py = p.y * TILE + TILE / 2;
  let angle = 0;
  if (p.dir === DIRS.left) angle = Math.PI;
  else if (p.dir === DIRS.up) angle = -Math.PI / 2;
  else if (p.dir === DIRS.down) angle = Math.PI / 2;
  const open = state.mode === 'dying' ? 1.15 : 0.08 + Math.abs(Math.sin(p.mouth)) * 0.34;
  ctx.fillStyle = '#facc15';
  ctx.beginPath();
  ctx.moveTo(px, py);
  ctx.arc(px, py, 8.5, angle + open, angle + Math.PI * 2 - open);
  ctx.closePath();
  ctx.fill();

  // Ghosts
  for (const g of state.ghosts) {
    const gx = g.x * TILE + TILE / 2;
    const gy = g.y * TILE + TILE / 2;
    const blink = g.state === 'frightened' && state.frightTimer < 2.0 && Math.floor(performance.now() / 140) % 2 === 0;
    if (g.state !== 'eaten') {
      ctx.fillStyle = g.state === 'frightened' ? (blink ? '#f8fafc' : '#2563eb') : g.color;
      ctx.beginPath();
      ctx.arc(gx, gy - 2, 8, Math.PI, 0);
      ctx.lineTo(gx + 8, gy + 7);
      ctx.lineTo(gx + 4, gy + 4);
      ctx.lineTo(gx, gy + 7);
      ctx.lineTo(gx - 4, gy + 4);
      ctx.lineTo(gx - 8, gy + 7);
      ctx.closePath();
      ctx.fill();
    }
    // Eyes
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(gx - 5, gy - 4, 4, 4);
    ctx.fillRect(gx + 1, gy - 4, 4, 4);
    ctx.fillStyle = g.state === 'frightened' ? '#facc15' : '#0f172a';
    ctx.fillRect(gx - 4 + g.dir.x, gy - 3 + g.dir.y, 2, 2);
    ctx.fillRect(gx + 2 + g.dir.x, gy - 3 + g.dir.y, 2, 2);
  }

  // Floating score popups
  ctx.font = 'bold 11px monospace';
  ctx.textAlign = 'center';
  for (const ft of state.floatingTexts) {
    ctx.fillStyle = ft.color;
    ctx.fillText(ft.text, ft.x, ft.y);
  }

  // Ready / Gameover overlay banner
  if (state.mode === 'ready' || state.mode === 'gameover') {
    ctx.fillStyle = 'rgba(15, 23, 42, 0.72)';
    ctx.fillRect(50, 168, 320, 82);
    ctx.strokeStyle = '#facc15';
    ctx.lineWidth = 2;
    ctx.strokeRect(50, 168, 320, 82);
    ctx.fillStyle = '#fef08a';
    ctx.font = 'bold 20px sans-serif';
    ctx.fillText(state.mode === 'ready' ? '초코미로 READY!' : 'GAME OVER', 210, 202);
    ctx.fillStyle = '#e2e8f0';
    ctx.font = '13px sans-serif';
    ctx.fillText(
      state.mode === 'ready' ? 'SPACE 또는 시작하기 버튼으로 출발' : `최종 ${state.score.toLocaleString('ko-KR')}점 · SPACE로 재도전`,
      210,
      228,
    );
  }
}

function setDirection(name) {
  if (DIRS[name]) {
    state.player.nextDir = DIRS[name];
    if (state.mode === 'ready') startNewGame();
  }
}

window.addEventListener('keydown', (e) => {
  if (e.target instanceof HTMLInputElement) return;
  if (e.code === 'ArrowLeft' || e.code === 'KeyA') {
    e.preventDefault();
    setDirection('left');
  } else if (e.code === 'ArrowRight' || e.code === 'KeyD') {
    e.preventDefault();
    setDirection('right');
  } else if (e.code === 'ArrowUp' || e.code === 'KeyW') {
    e.preventDefault();
    setDirection('up');
  } else if (e.code === 'ArrowDown' || e.code === 'KeyS') {
    e.preventDefault();
    setDirection('down');
  } else if (e.code === 'Space') {
    e.preventDefault();
    if (state.mode === 'ready' || state.mode === 'gameover') startNewGame();
  }
});

// Touch swipe support on canvas
let touchStart = null;
canvas?.addEventListener('touchstart', (e) => {
  if (e.touches.length > 0) {
    touchStart = { x: e.touches[0].clientX, y: e.touches[0].clientY };
  }
}, { passive: true });
canvas?.addEventListener('touchend', (e) => {
  if (!touchStart || e.changedTouches.length === 0) return;
  const dx = e.changedTouches[0].clientX - touchStart.x;
  const dy = e.changedTouches[0].clientY - touchStart.y;
  touchStart = null;
  if (Math.hypot(dx, dy) < 18) return;
  if (Math.abs(dx) > Math.abs(dy)) setDirection(dx > 0 ? 'right' : 'left');
  else setDirection(dy > 0 ? 'down' : 'up');
}, { passive: true });

document.querySelectorAll('[data-dir]').forEach((btn) => {
  btn.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    setDirection(btn.getAttribute('data-dir'));
  });
});

startBtn?.addEventListener('click', () => {
  if (state.mode !== 'playing') startNewGame();
});
restartBtn?.addEventListener('click', startNewGame);
soundBtn?.addEventListener('click', () => {
  const next = !synth.isEnabled();
  synth.setEnabled(next);
  soundBtn.setAttribute('aria-pressed', String(next));
  soundBtn.textContent = next ? '소리 ON' : '소리 OFF';
});

async function loadLeaderboard() {
  try {
    const data = await fetchJson('/api/arcade/maze/leaderboard?limit=10');
    renderArcadeBoard(boardBody, data.leaderboard);
  } catch {
    renderArcadeBoard(boardBody, [], '랭킹을 불러오지 못했습니다.');
  }
}

refreshBtn?.addEventListener('click', loadLeaderboard);

submitForm?.addEventListener('submit', async (e) => {
  e.preventDefault();
  if (state.submitted) return;
  const nickname = (nickInput?.value || '').trim();
  if (!nickname) return;
  writeStorage('archive_nick', nickname);
  if (submitBtn) submitBtn.disabled = true;
  if (submitStatus) submitStatus.textContent = '서버에서 기록 검증 중...';
  try {
    const data = await fetchJson('/api/arcade/maze/scores', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        nickname,
        stage: state.stage,
        dots: state.dotsTotal,
        pellets: state.pelletsTotal,
        ghosts: state.ghostsTotal,
        fruits: state.fruitsTotal,
      }),
    });
    state.submitted = true;
    renderArcadeBoard(boardBody, data.leaderboard);
    if (submitStatus) {
      submitStatus.textContent = `등록 완료! ${data.entry.rank}위 (${Number(data.entry.score).toLocaleString('ko-KR')}점)`;
    }
  } catch (err) {
    if (submitStatus) submitStatus.textContent = `등록 실패: ${err.message}`;
    if (submitBtn) submitBtn.disabled = false;
  }
});

// Boot loop
resetStageMap();
resetActors();
updateHud();
loadLeaderboard();

let lastTs = performance.now();
function frame(now) {
  const dt = Math.min(0.05, (now - lastTs) / 1000);
  lastTs = now;
  update(dt);
  render();
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
