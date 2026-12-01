import { ChiptuneAudio } from '/audio.js';
import { createRenderer, W } from '/renderer.js';
import {
  evaluateRound,
  evaluateTour,
  sanitizeNickname,
  TOUR_LENGTH,
} from '/scoring.js';

const STATE = {
  TITLE: 'TITLE',
  IDLE_DOOR: 'IDLE_DOOR',
  KNOCKING: 'KNOCKING',
  DOOR_OPENING: 'DOOR_OPENING',
  SINGING: 'SINGING',
  REACTION: 'REACTION',
  SLAMMED: 'SLAMMED',
  SOLD: 'SOLD',
  TOUR_COMPLETE: 'TOUR_COMPLETE',
};

const BASE_NOTES = [
  { char: '사', beat: 2, freq: 392.0, dur: 0.44, vibrato: false },
  { char: '랑', beat: 3, freq: 329.63, dur: 0.44, vibrato: false },
  { char: '해', beat: 4, freq: 392.0, dur: 0.46, vibrato: false },
  { char: '요~', beat: 5, freq: 440.0, dur: 0.72, vibrato: true },
];

const JUDGE = {
  PERFECT_WIN: 0.115,
  GOOD_WIN: 0.22,
  MISS_AFTER: 0.24,
  EARLY_IGNORE_BEFORE: 0.18,
};

const STAGES = [
  {
    id: 'sub_normal',
    houseStyle: 'submarine',
    houseLabel: '잠수함 깡통집',
    situationLabel: '초콜릿 방문판매',
    sky: 'day',
    beatSec: 0.58,
    pitchShift: 1.0,
    prop: 'none',
    saleChanceOnPerfect: 0.25,
    neighbor: { body: '#8b7cc8', shade: '#6353a3', fin: '#5c4d96', shirt: '#d97736', accessory: 'none' },
    lines: {
      idle: '노크할까? [SPACE]',
      greeting: '누구세요?',
      perfect1: '...잠깐, 좋은데?',
      perfect2: '그래도 안 사요!',
      good: '......',
      off: '으악! 내 귀!!',
      after: '...왜 닫았지?',
      buy: '노래에 반했어요! 살래요!',
      buyAfter: '하나 주세요!! 🍫',
    },
  },
  {
    id: 'moai_artist',
    houseStyle: 'moai',
    houseLabel: '모아이 석상집',
    situationLabel: '연주 방해',
    sky: 'day',
    beatSec: 0.56,
    pitchShift: 1.059,
    prop: 'clarinet',
    saleChanceOnPerfect: 0.25,
    neighbor: { body: '#7ec4b2', shade: '#529685', fin: '#3e7869', shirt: '#c48f45', accessory: 'beret' },
    lines: {
      idle: '안에서 삐리릭 소리나네?',
      greeting: '지금 연주 중인데?!',
      perfect1: '나보다 잘 부르잖아?!',
      perfect2: '예술 방해 금지!',
      good: '시끄러워 죽겠네...',
      off: '내 귀가 썩는다!!',
      after: '화음이 좋았는데...',
      buy: '진정한 예술가군... 사지!',
      buyAfter: '영감을 받았어! 🍫',
    },
  },
  {
    id: 'pine_choco',
    houseStyle: 'pineapple',
    houseLabel: '파인애플 하우스',
    situationLabel: '초콜릿 기대',
    sky: 'day',
    beatSec: 0.54,
    pitchShift: 1.122,
    prop: 'sparkle',
    saleChanceOnPerfect: 1.0, // Guaranteed chocolate sale on 4/4 PERFECT!
    neighbor: { body: '#f2c94c', shade: '#cca129', fin: '#b58918', shirt: '#e05a47', accessory: 'bowtie' },
    lines: {
      idle: '달콤한 냄새가 난다!',
      greeting: '혹시... 초콜릿?!',
      perfect1: '노래는 최고인데...',
      perfect2: '초콜릿은 안 팔아?!',
      good: '초콜릿 얘긴 어디 갔어?',
      off: '노래 말고 초콜릿 줘!!',
      after: '아 맞다, 초콜릿!',
      buy: '노래도 최고! 초콜릿 줘요!',
      buyAfter: '완전 감동이야!! 🍫',
    },
  },
  {
    id: 'shell_nap',
    houseStyle: 'shell',
    houseLabel: '조개껍데기 저택',
    situationLabel: '낮잠 방해',
    sky: 'sunset',
    beatSec: 0.65,
    pitchShift: 0.891,
    prop: 'zzz',
    saleChanceOnPerfect: 0.3,
    neighbor: { body: '#e88b48', shade: '#bd6528', fin: '#a3511a', shirt: '#7a5cc7', accessory: 'sleepcap' },
    lines: {
      idle: '조용히 불러야지...',
      greeting: '하암... 누구쇼...',
      perfect1: '음... 자장가 같네...',
      perfect2: '잘 자요... (쾅)',
      good: '잠 다 깼네...',
      off: '내 낮잠 돌려내!!',
      after: '자장가 성공인가?',
      buy: '자장가 값으로 하나 살게~',
      buyAfter: '잘 먹을게... 쿨쿨 🍫',
    },
  },
  {
    id: 'anchor_gym',
    houseStyle: 'anchor',
    houseLabel: '강철 닻 하우스',
    situationLabel: '득근 방해',
    sky: 'sunset',
    beatSec: 0.51,
    pitchShift: 0.944,
    prop: 'sweat',
    saleChanceOnPerfect: 0.25,
    neighbor: { body: '#4fa3d1', shade: '#31769e', fin: '#225878', shirt: '#dc2626', accessory: 'headband' },
    lines: {
      idle: '우와, 엄청 단단한 문!',
      greeting: '지금 세트 중인데!',
      perfect1: '심장에 좋은 노래군!',
      perfect2: '프로틴 아니면 안 사!',
      good: '근손실 온다...',
      off: '멘탈 근손실 왔다!!',
      after: '문이 엄청 세네...',
      buy: '당 보충용으로 하나 사지!',
      buyAfter: '득근 초콜릿!! 🍫',
    },
  },
  {
    id: 'ship_spooky',
    houseStyle: 'shipwreck',
    houseLabel: '유령 난파선',
    situationLabel: '심해 공포',
    sky: 'deep',
    beatSec: 0.52,
    pitchShift: 1.0,
    prop: 'lightning',
    saleChanceOnPerfect: 0.3,
    neighbor: { body: '#86efac', shade: '#4ade80', fin: '#22c55e', shirt: '#334155', accessory: 'ghost' },
    lines: {
      idle: '으스스하지만 노크!',
      greeting: '누구냐... 감히...',
      perfect1: '너무... 해맑잖아?!',
      perfect2: '으악 부담스러워!!',
      good: '공포 분위기 다 깨졌어...',
      off: '유령보다 무서운 음정!!',
      after: '친절한 유령이네~',
      buy: '100년 만의 감동이다... 살게!',
      buyAfter: '영혼까지 달콤해... 🍫',
    },
  },
  {
    id: 'krusty_krab',
    houseStyle: 'crab_trap',
    houseLabel: '집게리아 뒷문',
    situationLabel: '알바 중 방해',
    sky: 'day',
    beatSec: 0.50,
    pitchShift: 1.059,
    prop: 'none',
    saleChanceOnPerfect: 0.15,
    neighbor: { body: '#dc2626', shade: '#991b1b', fin: '#7f1d1d', shirt: '#60a5fa', accessory: 'crab' },
    lines: {
      idle: '게살버거 냄새가 진동한다!',
      greeting: '돈 내고 들어와!',
      perfect1: '음... 손님 모으기 좋겠는데?',
      perfect2: '노래 값도 받는다! (쾅)',
      good: '바쁜데 비켜!',
      off: '손님 다 도망간다!!',
      after: '초콜릿 안 사시나...',
      buy: '공짜 시식이면 받겠다!',
      buyAfter: '돈 벌 냄새가 나네! 🍫',
    },
  },
  {
    id: 'sandys_dome',
    houseStyle: 'treedome',
    houseLabel: '유리 돔 하우스',
    situationLabel: '실험 방해',
    sky: 'day',
    beatSec: 0.55,
    pitchShift: 1.0,
    prop: 'sparkle',
    saleChanceOnPerfect: 0.35,
    neighbor: { body: '#a16207', shade: '#713f12', fin: '#713f12', shirt: '#f8fafc', accessory: 'helmet' },
    lines: {
      idle: '우와, 안에 나무가 있네!',
      greeting: '지금 실험 중이야!',
      perfect1: '음파가 재밌네...',
      perfect2: '그래도 바빠!',
      good: '계산 다 꼬였잖아...',
      off: '유리 깨지겠다!!',
      after: '헬멧 써서 안 들렸나?',
      buy: '실험 간식으로 딱이네!',
      buyAfter: '당 보충 최고야! 🍫',
    },
  },
  {
    id: 'chum_bucket',
    houseStyle: 'bucket',
    houseLabel: '미끼 식당',
    situationLabel: '비밀 작전 중',
    sky: 'deep',
    beatSec: 0.52,
    pitchShift: 0.891,
    prop: 'none',
    saleChanceOnPerfect: 0.20,
    neighbor: { body: '#22c55e', shade: '#15803d', fin: '#166534', shirt: '#1e293b', accessory: 'cyclops' },
    lines: {
      idle: '어두컴컴한 쇠양동이다!',
      greeting: '비법 훔치러 왔냐?!',
      perfect1: '나쁘지 않군...',
      perfect2: '꺼져!',
      good: '작전 방해하지 마!',
      off: '고막 폭파 장치냐!!',
      after: '엄청 작은 아저씨네...',
      buy: '이 노래로 손님 끌어야지!',
      buyAfter: '사악하게 달콤하군!! 🍫',
    },
  },
];

// Rare special visitor: The iconic Chocoholic Fan!
const CHOCO_FAN_STAGE = {
  id: 'choco_fan',
  houseStyle: 'chocohouse',
  houseLabel: '초콜릿 광팬의 집',
  situationLabel: '★희귀 이벤트★',
  sky: 'day',
  beatSec: 0.53,
  pitchShift: 1.059,
  prop: 'sparkle',
  saleChanceOnPerfect: 1.0,
  saleOnGood: true, // Buys chocolate even on GOOD (as long as 0 cracks/misses!)
  neighbor: { body: '#d946ef', shade: '#a21caf', fin: '#86198f', shirt: '#facc15', accessory: 'chocoholic' },
  lines: {
    idle: '어? 안에서 초콜릿 외치는데?!',
    greeting: '초콜릿!! 초콜릿!!',
    perfect1: '초콜릿!! 전부 내놔!!',
    perfect2: '전부 사겠소!!',
    good: '노래도 좋고 초콜릿도 좋아!!',
    off: '삑사리 말고 초콜릿 내놔!!',
    after: '무서운 아저씨다...',
    buy: '초콜릿 전부 주시오!!',
    buyAfter: '초콜릿!!! 만세!!! 🍫',
  },
};

const audio = new ChiptuneAudio();
const canvas = document.getElementById('gameCanvas');
const hasCanvas2d = Boolean(canvas && typeof canvas.getContext === 'function' && canvas.getContext('2d'));
const renderScene = createRenderer(canvas, STATE);

// DOM elements
const actionBtn = document.getElementById('actionBtn');
const restartBtn = document.getElementById('restartBtn');
const modeTourBtn = document.getElementById('modeTourBtn');
const modeFreeBtn = document.getElementById('modeFreeBtn');
const stageTag = document.getElementById('stageTag');
const soundBtn = document.getElementById('soundBtn');
const crtBtn = document.getElementById('crtBtn');
const liveNickInput = document.getElementById('liveNickInput');
const submitBox = document.getElementById('submitBox');
const submitSummary = document.getElementById('submitSummary');
const submitForm = document.getElementById('submitForm');
const rankNickInput = document.getElementById('rankNickInput');
const submitRankBtn = document.getElementById('submitRankBtn');
const submitStatus = document.getElementById('submitStatus');
const leaderboardBody = document.getElementById('leaderboardBody');
const refreshBoardBtn = document.getElementById('refreshBoardBtn');
const tickerList = document.getElementById('tickerList');
const onlinePill = document.getElementById('onlinePill');
const onlineCountEl = document.getElementById('onlineCount');
const globalSlammedEl = document.getElementById('globalSlammed');
const globalSoldEl = document.getElementById('globalSold');

function readStoredNick() {
  try {
    return window.localStorage.getItem('patrick_nick') || '';
  } catch {
    return '';
  }
}

function writeStoredNick(value) {
  try {
    window.localStorage.setItem('patrick_nick', value);
  } catch {
    // Ignore storage errors when cookies/site storage are disabled.
  }
}

// Restore saved nickname
const savedNick = readStoredNick();
if (savedNick) {
  liveNickInput.value = savedNick;
  rankNickInput.value = savedNick;
}

const game = {
  mode: 'tour', // 'tour' | 'free'
  state: STATE.TITLE,
  time: 0,
  stateTime: 0,
  houseNum: 1,
  tourStages: [],
  currentStageObj: STAGES[0],

  score: 0,
  lastRoundScore: 0,
  slammedCount: 0,
  chocolatesSold: 0,
  perfectRounds: 0,
  streak: 0,
  tourRounds: [],
  tourSummary: null,
  rankSubmitted: false,

  doorOpen: 0,
  knockStep: 0,
  shakeTime: 0,
  shakeMag: 0,
  lightningFlash: 0,
  ambientPropTimer: 0,

  beatSec: 0.58,
  songDuration: 0.58 * 6.55,
  songTime: 0,
  lastMetronomeBeat: -1,
  notes: [],
  sungPhrase: '',
  lastJudgeText: '',
  lastJudgeColor: '#ffe066',
  lastJudgeTimer: 0,
  patrickMouth: 0,
  patrickMood: 'idle',
  neighborMood: 'normal',
  outcome: 'normal',
  pendingSale: false,

  crtEnabled: true,
  bubbles: [],
  clouds: [
    { x: 26, y: 34, speed: 3.5 },
    { x: 112, y: 26, speed: 2.4 },
    { x: 204, y: 42, speed: 4.1 },
  ],
  particles: [],
};

for (let i = 0; i < 12; i++) {
  game.bubbles.push({
    x: Math.random() * W,
    y: 22 + Math.random() * 110,
    r: Math.random() > 0.5 ? 2 : 1,
    speed: 7 + Math.random() * 10,
    phase: Math.random() * Math.PI * 2,
  });
}

function shuffleCopy(items) {
  const copy = [...items];
  for (let i = copy.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [copy[i], copy[j]] = [copy[j], copy[i]];
  }
  return copy;
}

function buildTourPlan() {
  // Always include pine_choco in slots 0..3 so every 6-house tour has a fair guaranteed-sale
  // baseline, fill the other 5 slots with distinct shuffled houses from the remaining 8 stages,
  // and keep the 35% rare Chocoholic Fan invasion on slot 4 or 5 without overwriting pine_choco.
  const pine = STAGES.find((s) => s.id === 'pine_choco');
  const others = shuffleCopy(STAGES.filter((s) => s.id !== 'pine_choco'));
  const selected = others.slice(0, TOUR_LENGTH - 1);
  const pineSlot = Math.floor(Math.random() * 4);
  selected.splice(pineSlot, 0, pine);

  if (Math.random() < 0.35) {
    const slot = Math.random() < 0.5 ? 4 : 5;
    selected[slot] = CHOCO_FAN_STAGE;
  }
  return selected;
}

function resetRun(goToIdle) {
  game.houseNum = 1;
  game.score = 0;
  game.lastRoundScore = 0;
  game.slammedCount = 0;
  game.chocolatesSold = 0;
  game.perfectRounds = 0;
  game.streak = 0;
  game.tourRounds = [];
  game.tourSummary = null;
  game.rankSubmitted = false;
  game.particles = [];
  game.tourStages = buildTourPlan();
  game.currentStageObj = game.tourStages[0];
  submitBox.classList.add('hidden');
  submitStatus.textContent = '';
  submitRankBtn.disabled = false;
  enterState(goToIdle ? STATE.IDLE_DOOR : STATE.TITLE);
}

function spawnParticle(p) {
  game.particles.push({
    x: p.x,
    y: p.y,
    vx: p.vx || 0,
    vy: p.vy || -18,
    life: p.life || 0.9,
    maxLife: p.life || 0.9,
    type: p.type || 'note',
    color: p.color || '#ffe066',
    text: p.text || '',
  });
}

function triggerShake(duration, magnitude) {
  game.shakeTime = Math.max(game.shakeTime, duration);
  game.shakeMag = Math.max(game.shakeMag, magnitude);
}

function resetRoundNotes() {
  const st = game.currentStageObj;
  game.beatSec = st.beatSec;
  game.songDuration = st.beatSec * 6.55;
  game.notes = BASE_NOTES.map((d) => ({
    char: d.char,
    beat: d.beat,
    time: st.beatSec * d.beat,
    freq: d.freq * st.pitchShift,
    dur: d.dur * (st.beatSec / 0.58),
    vibrato: d.vibrato,
    state: 'pending',
    hitTime: null,
  }));
  game.sungPhrase = '';
  game.songTime = 0;
  game.lastMetronomeBeat = -1;
  game.lastJudgeText = '';
  game.lastJudgeTimer = 0;
}

function postLiveEvent(type, stageId) {
  const nickname = sanitizeNickname(liveNickInput.value) || '익명 뚱이';
  fetch('/api/events', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ type, stageId, nickname }),
  }).catch(() => {});
}

function enterState(next) {
  const st = game.currentStageObj;
  game.state = next;
  game.stateTime = 0;

  if (next === STATE.IDLE_DOOR) {
    game.doorOpen = 0;
    game.patrickMood = 'idle';
    game.neighborMood = 'normal';
    game.patrickMouth = 0;
    game.sungPhrase = '';
    game.lastJudgeText = '';
    game.pendingSale = false;
  } else if (next === STATE.KNOCKING) {
    game.knockStep = 0;
    game.patrickMood = 'idle';
  } else if (next === STATE.DOOR_OPENING) {
    audio.playDoorOpen(st.houseStyle === 'shipwreck');
    game.neighborMood =
      st.id === 'pine_choco' || st.id === 'choco_fan' ? 'excited' : 'normal';
  } else if (next === STATE.SINGING) {
    resetRoundNotes();
    game.patrickMood = 'sing';
  } else if (next === STATE.REACTION) {
    const noteGrades = game.notes.map((n) => (n.state === 'pending' ? 'miss' : n.state));
    const perfCount = noteGrades.filter((g) => g === 'perfect').length;
    const badCount = noteGrades.filter((g) => g === 'off' || g === 'miss').length;

    let willSell = false;
    if (perfCount === 4) {
      game.outcome = 'perfect';
      willSell = Math.random() < (st.saleChanceOnPerfect ?? 0.25);
    } else if (badCount === 0) {
      game.outcome = 'good';
      willSell = Boolean(st.saleOnGood);
    } else {
      game.outcome = 'disaster';
      willSell = false;
    }

    game.pendingSale = willSell;
    const roundRecord = { stageId: st.id, notes: noteGrades, soldChocolate: willSell };
    const evaluated = evaluateRound(roundRecord, game.streak);

    game.lastRoundScore = evaluated.roundScore;
    game.score += evaluated.roundScore;
    game.streak = evaluated.nextStreak;
    if (evaluated.isPerfectHouse) game.perfectRounds += 1;
    if (game.mode === 'tour') {
      game.tourRounds.push(roundRecord);
    }

    if (willSell) {
      game.neighborMood = 'blush';
      game.patrickMood = 'perfect';
    } else if (game.outcome === 'perfect') {
      game.neighborMood = 'blush';
      game.patrickMood = 'perfect';
    } else if (game.outcome === 'good') {
      game.neighborMood = 'deadpan';
      game.patrickMood = 'sing';
    } else {
      game.neighborMood = 'horrified';
      game.patrickMood = 'crack';
    }

    if (perfCount === 4 || willSell) {
      for (let i = 0; i < 6; i++) {
        spawnParticle({
          x: 88 + (Math.random() - 0.5) * 44,
          y: 86 + (Math.random() - 0.5) * 20,
          vx: (Math.random() - 0.5) * 24,
          vy: -22 - Math.random() * 14,
          life: 1.1,
          type: 'heart',
          color: '#ff5c8a',
        });
      }
    }
  } else if (next === STATE.SOLD) {
    game.doorOpen = 1;
    game.chocolatesSold += 1;
    game.patrickMood = 'happy';
    game.neighborMood = 'bought';
    game.patrickMouth = 0;
    audio.playChocolateSold();
    postLiveEvent('sold', st.id);

    for (let i = 0; i < 14; i++) {
      spawnParticle({
        x: 130 + (Math.random() - 0.5) * 60,
        y: 95 + (Math.random() - 0.5) * 20,
        vx: (Math.random() - 0.5) * 54,
        vy: -32 - Math.random() * 28,
        life: 0.9 + Math.random() * 0.4,
        type: i % 3 === 0 ? 'heart' : 'coin',
        color: '#ff6b9c',
      });
    }
  } else if (next === STATE.SLAMMED) {
    const isHeavyHouse = st.houseStyle === 'anchor' || st.houseStyle === 'bucket';
    const extraHard = isHeavyHouse || game.outcome === 'perfect' || game.outcome === 'disaster';
    game.doorOpen = 0;
    game.slammedCount += 1;
    game.patrickMood = 'stunned';
    game.patrickMouth = 0;
    triggerShake(
      isHeavyHouse ? 0.42 : extraHard ? 0.32 : 0.22,
      isHeavyHouse ? 6.5 : extraHard ? 5 : 3
    );
    audio.playDoorSlam(extraHard);
    audio.playTuba(
      game.outcome === 'disaster'
        ? 'disaster'
        : game.outcome === 'perfect' || isHeavyHouse
        ? 'dramatic'
        : 'normal'
    );
    postLiveEvent('slammed', st.id);

    for (let i = 0; i < (isHeavyHouse ? 12 : 8); i++) {
      spawnParticle({
        x: 164,
        y: 78 + Math.random() * 58,
        vx: -28 - Math.random() * 38,
        vy: (Math.random() - 0.5) * 26,
        life: 0.45 + Math.random() * 0.22,
        type: 'dust',
        color: '#e8f4f8',
      });
    }
  } else if (next === STATE.TOUR_COMPLETE) {
    game.tourSummary = evaluateTour(game.tourRounds);
    submitSummary.textContent = `총점 ${game.tourSummary.score}점 (${game.tourSummary.grade}등급) · 초콜릿 판매 ${game.tourSummary.chocolatesSold}개 · 문전박대 ${game.tourSummary.slammedCount}회 · 완벽 열창 ${game.tourSummary.perfectHouses}집`;
    if (liveNickInput.value && !rankNickInput.value) {
      rankNickInput.value = liveNickInput.value;
    }
    submitBox.classList.remove('hidden');
  }

  syncControls();
}

function judgeSingInput() {
  if (game.songTime < JUDGE.EARLY_IGNORE_BEFORE) return;
  const nextPending = game.notes.find((n) => n.state === 'pending');
  if (!nextPending) return;

  const diff = game.songTime - nextPending.time;
  const earlyCap = -Math.min(0.34, game.beatSec * 0.62);
  if (diff < earlyCap) return;

  const absDiff = Math.abs(diff);
  let grade = 'off';
  if (absDiff <= JUDGE.PERFECT_WIN) grade = 'perfect';
  else if (absDiff <= JUDGE.GOOD_WIN) grade = 'good';

  nextPending.state = grade;
  nextPending.hitTime = game.songTime;
  game.patrickMouth = 1.0;

  audio.playSingNote(nextPending, grade);
  game.sungPhrase += grade === 'off' ? nextPending.char + '꿹' : nextPending.char;

  if (grade === 'perfect') {
    game.patrickMood = 'perfect';
    game.lastJudgeText = '완벽!!';
    game.lastJudgeColor = '#ffe066';
    game.lastJudgeTimer = 0.55;
    spawnParticle({ x: 102, y: 92, vx: 16 + Math.random() * 14, vy: -24, life: 0.95, type: 'heart', color: '#ff6b9c' });
    spawnParticle({ x: 108, y: 86, vx: 24, vy: -16, life: 0.9, type: 'note', color: '#ffe066' });
  } else if (grade === 'good') {
    game.patrickMood = 'sing';
    game.lastJudgeText = '좋아!';
    game.lastJudgeColor = '#7cf29c';
    game.lastJudgeTimer = 0.5;
    spawnParticle({ x: 104, y: 90, vx: 18, vy: -20, life: 0.85, type: 'note', color: '#7cf29c' });
  } else {
    game.patrickMood = 'crack';
    game.lastJudgeText = diff < 0 ? '너무 빨라! 삑!' : '삑사리!!';
    game.lastJudgeColor = '#ff6b6b';
    game.lastJudgeTimer = 0.6;
    triggerShake(0.12, 2);
    spawnParticle({ x: 104, y: 90, vx: 22, vy: -18, life: 0.8, type: 'crack', color: '#ff6b6b' });
  }

  syncControls();
}

function advanceHouse() {
  if (game.mode === 'tour' && game.houseNum >= TOUR_LENGTH) {
    enterState(STATE.TOUR_COMPLETE);
    return;
  }

  game.houseNum += 1;
  if (game.mode === 'tour') {
    game.currentStageObj = game.tourStages[game.houseNum - 1];
  } else if (game.houseNum <= STAGES.length) {
    game.currentStageObj = STAGES[game.houseNum - 1];
  } else if (Math.random() < 0.18 && game.currentStageObj.id !== 'choco_fan') {
    game.currentStageObj = CHOCO_FAN_STAGE;
  } else {
    const pool = STAGES.filter((s) => s.id !== game.currentStageObj.id);
    game.currentStageObj = pool[Math.floor(Math.random() * pool.length)];
  }
  game.particles = [];
  enterState(STATE.IDLE_DOOR);
}

function handlePrimaryAction() {
  audio.ensureContext();

  if (game.state === STATE.TITLE) {
    audio.playStart();
    enterState(STATE.IDLE_DOOR);
  } else if (game.state === STATE.IDLE_DOOR) {
    enterState(STATE.KNOCKING);
  } else if (game.state === STATE.SINGING) {
    judgeSingInput();
  } else if ((game.state === STATE.SLAMMED || game.state === STATE.SOLD) && game.stateTime >= 0.45) {
    advanceHouse();
  } else if (game.state === STATE.TOUR_COMPLETE) {
    resetRun(true);
  }
}

function update(dt) {
  const st = game.currentStageObj;
  game.time += dt;
  game.stateTime += dt;

  if (game.shakeTime > 0) game.shakeTime = Math.max(0, game.shakeTime - dt);
  if (game.lastJudgeTimer > 0) game.lastJudgeTimer = Math.max(0, game.lastJudgeTimer - dt);
  if (game.patrickMouth > 0) game.patrickMouth = Math.max(0, game.patrickMouth - dt * 2.2);
  if (game.lightningFlash > 0) game.lightningFlash = Math.max(0, game.lightningFlash - dt * 3.5);

  game.ambientPropTimer += dt;
  if (game.ambientPropTimer >= 0.95) {
    game.ambientPropTimer = 0;
    if (st.prop === 'zzz' && game.state === STATE.IDLE_DOOR) {
      spawnParticle({ x: 212, y: 44, vx: 6, vy: -12, life: 1.1, type: 'text', text: 'Zzz', color: '#c4b5fd' });
    } else if (st.prop === 'clarinet' && game.state === STATE.IDLE_DOOR) {
      spawnParticle({ x: 196, y: 50, vx: -10, vy: -14, life: 0.9, type: 'crack', color: '#fbbf24' });
    } else if (st.prop === 'lightning' && Math.random() < 0.35) {
      game.lightningFlash = 0.85;
    }
  }

  for (const c of game.clouds) {
    c.x += c.speed * dt;
    if (c.x > W + 24) c.x = -24;
  }
  for (const b of game.bubbles) {
    b.y -= (st.sky === 'deep' ? b.speed * 1.45 : b.speed) * dt;
    if (b.y < 18) {
      b.y = 132;
      b.x = Math.random() * W;
    }
  }
  for (let i = game.particles.length - 1; i >= 0; i--) {
    const p = game.particles[i];
    p.x += p.vx * dt;
    p.y += p.vy * dt;
    p.life -= dt;
    if (p.life <= 0) game.particles.splice(i, 1);
  }

  if (game.state === STATE.KNOCKING) {
    const knockTimes = [0.06, 0.28, 0.50];
    while (game.knockStep < knockTimes.length && game.stateTime >= knockTimes[game.knockStep]) {
      audio.playKnock(st.houseStyle);
      triggerShake(0.08, 1.5);
      spawnParticle({
        x: 158,
        y: 96 + (game.knockStep - 1) * 7,
        vx: -10,
        vy: -14,
        life: 0.45,
        type: 'text',
        text: st.houseStyle === 'anchor' || st.houseStyle === 'bucket' ? '깡!' : '똑!',
        color: '#fff3a1',
      });
      game.knockStep += 1;
    }
    if (game.stateTime >= 0.85) enterState(STATE.DOOR_OPENING);
  } else if (game.state === STATE.DOOR_OPENING) {
    game.doorOpen = Math.min(1, game.stateTime / 0.25);
    if (game.stateTime >= 0.82) enterState(STATE.SINGING);
  } else if (game.state === STATE.SINGING) {
    game.songTime += dt;
    const currentBeat = Math.floor(game.songTime / game.beatSec);
    if (currentBeat !== game.lastMetronomeBeat && currentBeat >= 0 && currentBeat <= 1) {
      game.lastMetronomeBeat = currentBeat;
      audio.playMetronome(currentBeat === 1);
    }

    for (const n of game.notes) {
      if (n.state === 'pending' && game.songTime > n.time + JUDGE.MISS_AFTER) {
        n.state = 'miss';
        audio.playSingNote(n, 'miss');
        game.patrickMood = 'crack';
        game.sungPhrase += '...';
        game.lastJudgeText = '놓침!';
        game.lastJudgeColor = '#ff8787';
        game.lastJudgeTimer = 0.5;
        spawnParticle({ x: 82, y: 80, vx: -8, vy: -12, life: 0.7, type: 'sweat', color: '#74d7ff' });
        syncControls();
      }
    }

    const allResolved = game.notes.every((n) => n.state !== 'pending');
    if ((allResolved && game.songTime >= game.songDuration - 0.08) || game.songTime >= game.songDuration + 0.14) {
      enterState(STATE.REACTION);
    }
  } else if (game.state === STATE.REACTION) {
    const waitDur = game.pendingSale
      ? 0.72
      : game.outcome === 'perfect'
      ? 1.12
      : game.outcome === 'disaster'
      ? 0.58
      : 0.76;
    if (game.stateTime >= waitDur) {
      enterState(game.pendingSale ? STATE.SOLD : STATE.SLAMMED);
    }
  }
}

function syncControls() {
  const st = game.currentStageObj;
  if (game.state === STATE.TITLE) {
    actionBtn.textContent = '시작하기 [SPACE]';
    stageTag.textContent = game.mode === 'tour' ? '6집 투어 랭킹전' : '자유 방문 모드';
  } else if (game.state === STATE.IDLE_DOOR) {
    actionBtn.textContent = '똑똑 노크 [SPACE]';
    stageTag.textContent = `${st.houseLabel} · ${st.situationLabel}`;
  } else if (game.state === STATE.KNOCKING || game.state === STATE.DOOR_OPENING) {
    actionBtn.textContent = '문 열리는 중...';
    stageTag.textContent = st.situationLabel;
  } else if (game.state === STATE.SINGING) {
    const next = game.notes.find((n) => n.state === 'pending');
    actionBtn.textContent = next ? `노래하기: "${next.char}"` : '열창 완료!';
    stageTag.textContent = `${Math.round(60 / game.beatSec)} BPM`;
  } else if (game.state === STATE.REACTION) {
    actionBtn.textContent = '두근두근...';
    stageTag.textContent = '이웃의 반응은...?';
  } else if (game.state === STATE.SOLD) {
    actionBtn.textContent =
      game.mode === 'tour' && game.houseNum >= TOUR_LENGTH ? '투어 결과 [SPACE]' : '다음 집으로 [SPACE]';
    stageTag.textContent = '초콜릿 판매 성공!!';
  } else if (game.state === STATE.SLAMMED) {
    actionBtn.textContent =
      game.mode === 'tour' && game.houseNum >= TOUR_LENGTH ? '투어 결과 [SPACE]' : '다음 집으로 [SPACE]';
    stageTag.textContent = '문전박대 당했습니다!';
  } else if (game.state === STATE.TOUR_COMPLETE) {
    actionBtn.textContent = '새 투어 도전 [SPACE]';
    stageTag.textContent = '아래에서 랭킹을 등록하세요';
  }
}

// =========================================================================
// ONLINE LEADERBOARD & REAL-TIME SSE CLIENT
// =========================================================================
const periodFilterBtns = Array.from(document.querySelectorAll('[data-board-period]'));
const categoryFilterBtns = Array.from(document.querySelectorAll('[data-board-category]'));
let activeBoardPeriod = 'all';
let activeBoardCategory = 'score';
let boardFetchSeq = 0;

function isDefaultBoardFilter() {
  return activeBoardPeriod === 'all' && activeBoardCategory === 'score';
}

function emptyLeaderboardMessage() {
  if (activeBoardPeriod === 'daily') return '오늘 등록된 기록이 아직 없어요.';
  if (activeBoardPeriod === 'weekly') return '이번 주 등록된 기록이 아직 없어요.';
  return '아직 등록된 기록이 없어요. 첫 1위가 되어보세요!';
}

function renderLeaderboard(list) {
  leaderboardBody.textContent = '';
  if (!Array.isArray(list) || list.length === 0) {
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    td.colSpan = 5;
    td.className = 'empty-note';
    td.textContent = emptyLeaderboardMessage();
    tr.appendChild(td);
    leaderboardBody.appendChild(tr);
    return;
  }

  for (const row of list.slice(0, 10)) {
    const tr = document.createElement('tr');

    const rankTd = document.createElement('td');
    rankTd.textContent = String(row.rank);
    const nickTd = document.createElement('td');
    nickTd.textContent = row.nickname;
    const scoreTd = document.createElement('td');
    scoreTd.className = 'num';
    scoreTd.textContent = String(row.score);
    const chocoTd = document.createElement('td');
    chocoTd.className = 'num';
    chocoTd.textContent = `${row.chocolatesSold}개`;
    const gradeTd = document.createElement('td');
    gradeTd.className = 'num';
    const badge = document.createElement('span');
    badge.className = `grade-badge grade-${row.grade}`;
    badge.textContent = row.grade;
    gradeTd.appendChild(badge);

    tr.append(rankTd, nickTd, scoreTd, chocoTd, gradeTd);
    leaderboardBody.appendChild(tr);
  }
}

function renderGlobalStats(stats, onlineCount) {
  if (typeof onlineCount === 'number') {
    onlinePill.classList.remove('offline');
    onlineCountEl.textContent = `실시간 접속 ${onlineCount}명`;
  }
  if (stats) {
    globalSlammedEl.textContent = `전 세계 문전박대 ${stats.totalSlammed}`;
    globalSoldEl.textContent = `전 세계 초콜릿 판매 ${stats.totalSold}`;
  }
}

const latestTickerEl = document.getElementById('latestTicker');
const tickerItems = [];
function addTickerItem(entry, prepend = true) {
  if (!entry || !entry.message) return;
  if (prepend) tickerItems.unshift(entry);
  else tickerItems.push(entry);
  if (tickerItems.length > 15) tickerItems.length = 15;

  if (latestTickerEl && tickerItems.length > 0) {
    latestTickerEl.textContent = tickerItems[0].message;
  }

  tickerList.textContent = '';
  for (const item of tickerItems) {
    const li = document.createElement('li');
    li.className = `ticker-item ${item.kind || ''}`;
    li.textContent = item.message;
    tickerList.appendChild(li);
  }
}

async function fetchLeaderboard() {
  const reqSeq = ++boardFetchSeq;
  const params = new URLSearchParams({
    limit: '10',
    period: activeBoardPeriod,
    category: activeBoardCategory,
  });
  try {
    const res = await fetch(`/api/leaderboard?${params.toString()}`);
    if (!res.ok) return;
    const data = await res.json();
    if (reqSeq !== boardFetchSeq) return;
    renderLeaderboard(data.leaderboard);
    renderGlobalStats(data.stats, data.onlineCount);
  } catch {
    if (reqSeq !== boardFetchSeq) return;
    onlinePill.classList.add('offline');
    onlineCountEl.textContent = '오프라인';
  }
}

function connectStream() {
  if (typeof EventSource === 'undefined') {
    fetchLeaderboard();
    return;
  }
  let es;
  try {
    es = new EventSource('/api/stream');
  } catch {
    fetchLeaderboard();
    return;
  }
  let receivedInit = false;
  es.addEventListener('init', (ev) => {
    receivedInit = true;
    const data = JSON.parse(ev.data);
    if (isDefaultBoardFilter()) {
      renderLeaderboard(data.leaderboard);
    } else {
      fetchLeaderboard();
    }
    renderGlobalStats(data.stats, data.onlineCount);
    tickerItems.length = 0;
    if (Array.isArray(data.recentEvents) && data.recentEvents.length > 0) {
      data.recentEvents.forEach((item) => addTickerItem(item, false));
    }
  });
  es.addEventListener('presence', (ev) => {
    const data = JSON.parse(ev.data);
    renderGlobalStats(null, data.onlineCount);
  });
  es.addEventListener('leaderboard', (ev) => {
    const data = JSON.parse(ev.data);
    if (isDefaultBoardFilter()) {
      renderLeaderboard(data.leaderboard);
    } else {
      fetchLeaderboard();
    }
    renderGlobalStats(data.stats, undefined);
  });
  es.addEventListener('stats', (ev) => {
    const data = JSON.parse(ev.data);
    renderGlobalStats(data.stats, undefined);
  });
  es.addEventListener('ticker', (ev) => {
    addTickerItem(JSON.parse(ev.data), true);
  });
  es.onerror = () => {
    onlinePill.classList.add('offline');
    onlineCountEl.textContent = '재연결 중...';
    if (!receivedInit) {
      fetchLeaderboard();
    }
  };
}

// =========================================================================
// INPUT & FORM HANDLERS
// =========================================================================
canvas.addEventListener('pointerdown', (e) => {
  e.preventDefault();
  handlePrimaryAction();
});

actionBtn.addEventListener('pointerdown', (e) => {
  e.preventDefault();
  actionBtn.blur();
  handlePrimaryAction();
});

restartBtn.addEventListener('click', () => {
  restartBtn.blur();
  resetRun(true);
});

modeTourBtn.addEventListener('click', () => {
  game.mode = 'tour';
  modeTourBtn.classList.add('active');
  modeFreeBtn.classList.remove('active');
  modeTourBtn.blur();
  resetRun(false);
});

modeFreeBtn.addEventListener('click', () => {
  game.mode = 'free';
  modeFreeBtn.classList.add('active');
  modeTourBtn.classList.remove('active');
  modeFreeBtn.blur();
  resetRun(false);
});

soundBtn.addEventListener('click', () => {
  audio.muted = !audio.muted;
  soundBtn.textContent = audio.muted ? '소리 OFF' : '소리 ON';
  soundBtn.setAttribute('aria-pressed', String(!audio.muted));
  soundBtn.blur();
});

crtBtn.addEventListener('click', () => {
  game.crtEnabled = !game.crtEnabled;
  crtBtn.textContent = game.crtEnabled ? 'CRT ON' : 'CRT OFF';
  crtBtn.setAttribute('aria-pressed', String(game.crtEnabled));
  crtBtn.blur();
});

liveNickInput.addEventListener('input', () => {
  writeStoredNick(sanitizeNickname(liveNickInput.value));
});

refreshBoardBtn.addEventListener('click', () => {
  refreshBoardBtn.blur();
  fetchLeaderboard();
});

for (const btn of periodFilterBtns) {
  btn.addEventListener('click', () => {
    const nextPeriod = btn.dataset.boardPeriod;
    if (!nextPeriod || nextPeriod === activeBoardPeriod) return;
    activeBoardPeriod = nextPeriod;
    for (const item of periodFilterBtns) {
      const selected = item === btn;
      item.classList.toggle('active', selected);
      item.setAttribute('aria-pressed', String(selected));
    }
    btn.blur();
    fetchLeaderboard();
  });
}

for (const btn of categoryFilterBtns) {
  btn.addEventListener('click', () => {
    const nextCategory = btn.dataset.boardCategory;
    if (!nextCategory || nextCategory === activeBoardCategory) return;
    activeBoardCategory = nextCategory;
    for (const item of categoryFilterBtns) {
      const selected = item === btn;
      item.classList.toggle('active', selected);
      item.setAttribute('aria-pressed', String(selected));
    }
    btn.blur();
    fetchLeaderboard();
  });
}

submitForm.addEventListener('submit', async (e) => {
  e.preventDefault();
  if (game.rankSubmitted || game.tourRounds.length !== TOUR_LENGTH) return;
  const nickname = sanitizeNickname(rankNickInput.value);
  if (!nickname) {
    submitStatus.textContent = '닉네임을 1~12글자로 입력해 주세요.';
    return;
  }
  writeStoredNick(nickname);
  liveNickInput.value = nickname;
  submitRankBtn.disabled = true;
  submitStatus.textContent = '서버에 기록을 검증·등록하는 중...';

  try {
    const res = await fetch('/api/scores', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ nickname, rounds: game.tourRounds }),
    });
    const data = await res.json();
    if (!res.ok) {
      submitStatus.textContent = data.error || '등록에 실패했습니다.';
      submitRankBtn.disabled = false;
      return;
    }
    game.rankSubmitted = true;
    submitStatus.textContent = `등록 완료! 글로벌 ${data.entry.rank}위 (${data.entry.score}점 · ${data.entry.grade}등급)`;
    if (isDefaultBoardFilter()) {
      renderLeaderboard(data.leaderboard);
    } else {
      fetchLeaderboard();
    }
    renderGlobalStats(data.stats, undefined);
  } catch {
    submitStatus.textContent = '서버 연결에 실패했습니다. 잠시 후 다시 시도해 주세요.';
    submitRankBtn.disabled = false;
  }
});

window.addEventListener('keydown', (e) => {
  const tag = document.activeElement && document.activeElement.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA') return;
  if (e.repeat) return;
  if (e.code === 'Space' || e.code === 'Enter' || e.code === 'KeyZ' || e.code === 'KeyJ') {
    e.preventDefault();
    handlePrimaryAction();
  }
});

// Init
resetRun(false);
if (!hasCanvas2d) {
  stageTag.textContent = '캔버스 2D가 차단되어 화면을 그릴 수 없습니다 (브라우저 확장 확인)';
}
connectStream();

let lastTs = performance.now();
function frame(ts) {
  const dt = Math.min(0.05, Math.max(0, (ts - lastTs) / 1000));
  lastTs = ts;
  update(dt);
  renderScene(game, game.currentStageObj);
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
