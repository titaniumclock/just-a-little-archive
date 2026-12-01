/**
 * Client-side preview scoring mirror for immediate HUD feedback.
 * Ranked score authority lives in the Rust backend (src/scoring.rs), which
 * recomputes and validates every submitted 6-house tour from raw rounds.
 */

export const TOUR_LENGTH = 6;

export const VALID_NOTE_GRADES = new Set(['perfect', 'good', 'off', 'miss']);
export const VALID_STAGE_IDS = new Set([
  'sub_normal',
  'moai_artist',
  'pine_choco',
  'shell_nap',
  'anchor_gym',
  'ship_spooky',
  'choco_fan',
  'krusty_krab',
  'sandys_dome',
  'chum_bucket',
]);

export const SCORE_RULES = Object.freeze({
  NOTE_PERFECT: 100,
  NOTE_GOOD: 50,
  NOTE_OFF: 0,
  NOTE_MISS: 0,
  PERFECT_HOUSE_BONUS: 150,
  CHOCOLATE_SOLD_BONUS: 300,
  STREAK_STEP_BONUS: 50,
});

export function evaluateRound(round, prevPerfectStreak = 0) {
  if (!round || typeof round !== 'object') {
    throw new Error('Invalid round payload');
  }
  const { stageId, notes, soldChocolate } = round;
  if (!VALID_STAGE_IDS.has(stageId)) {
    throw new Error(`Invalid stageId: ${stageId}`);
  }
  if (!Array.isArray(notes) || notes.length !== 4) {
    throw new Error('Each round must contain exactly 4 note judgments');
  }

  let perfectNotes = 0;
  let goodNotes = 0;
  let badNotes = 0;
  let noteScore = 0;

  for (const grade of notes) {
    if (!VALID_NOTE_GRADES.has(grade)) {
      throw new Error(`Invalid note grade: ${grade}`);
    }
    if (grade === 'perfect') {
      perfectNotes += 1;
      noteScore += SCORE_RULES.NOTE_PERFECT;
    } else if (grade === 'good') {
      goodNotes += 1;
      noteScore += SCORE_RULES.NOTE_GOOD;
    } else {
      badNotes += 1;
    }
  }

  const isPerfectHouse = perfectNotes === 4;
  const canSell = isPerfectHouse || (stageId === 'choco_fan' && badNotes === 0);
  const sold = Boolean(soldChocolate) && canSell;

  const nextStreak = isPerfectHouse ? prevPerfectStreak + 1 : 0;
  const perfectBonus = isPerfectHouse ? SCORE_RULES.PERFECT_HOUSE_BONUS : 0;
  const streakBonus =
    isPerfectHouse && nextStreak >= 2
      ? SCORE_RULES.STREAK_STEP_BONUS * (nextStreak - 1)
      : 0;
  const saleBonus = sold ? SCORE_RULES.CHOCOLATE_SOLD_BONUS : 0;

  return {
    stageId,
    perfectNotes,
    goodNotes,
    badNotes,
    isPerfectHouse,
    sold,
    slammed: !sold,
    nextStreak,
    roundScore: noteScore + perfectBonus + streakBonus + saleBonus,
  };
}

export function evaluateTour(rounds) {
  if (!Array.isArray(rounds) || rounds.length !== TOUR_LENGTH) {
    throw new Error(`Tour submission must contain exactly ${TOUR_LENGTH} rounds`);
  }

  let totalScore = 0;
  let chocolatesSold = 0;
  let slammedCount = 0;
  let perfectHouses = 0;
  let streak = 0;
  let maxStreak = 0;

  for (const round of rounds) {
    const res = evaluateRound(round, streak);
    totalScore += res.roundScore;
    if (res.sold) chocolatesSold += 1;
    if (res.slammed) slammedCount += 1;
    if (res.isPerfectHouse) perfectHouses += 1;
    streak = res.nextStreak;
    if (streak > maxStreak) maxStreak = streak;
  }

  return {
    score: totalScore,
    chocolatesSold,
    slammedCount,
    perfectHouses,
    maxStreak,
    grade: computeGrade(totalScore, chocolatesSold),
  };
}

export function computeGrade(score, chocolatesSold) {
  if (score >= 3800 || (score >= 3400 && chocolatesSold >= 2)) return 'S';
  if (score >= 2700) return 'A';
  if (score >= 1700) return 'B';
  return 'C';
}

export function sanitizeNickname(raw) {
  if (typeof raw !== 'string') return '';
  const cleaned = raw
    .replace(/\s+/g, ' ')
    .replace(/[\u0000-\u001F\u007F]/g, '')
    .trim();
  return Array.from(cleaned).slice(0, 12).join('');
}
