// Procedural Web Audio synthesizer supporting all 23 v1.6.x Blockheads SoundCues.

export function createBlockheadsAudio() {
  let ctx = null;
  let enabled = true;
  let noiseBuffer = null;
  const lastCueTime = new Map();

  function ensureContext() {
    if (!enabled) return null;
    try {
      if (ctx && ctx.state === 'closed') {
        ctx = null;
        noiseBuffer = null;
      }
      if (!ctx) {
        const AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) return null;
        ctx = new AC();
      }
      if (ctx && ctx.state === 'suspended' && typeof ctx.resume === 'function') {
        try {
          const p = ctx.resume();
          if (p && typeof p.catch === 'function') {
            p.catch(() => {});
          }
        } catch {
          // Ignore synchronous resume failures in restricted audio environments.
        }
      }
      if (!noiseBuffer && ctx && typeof ctx.createBuffer === 'function') {
        try {
          const sampleRate =
            Number.isFinite(ctx.sampleRate) && ctx.sampleRate > 0 ? ctx.sampleRate : 44100;
          const length = Math.max(1, Math.floor(sampleRate * 0.25));
          const buf = ctx.createBuffer(1, length, sampleRate);
          const data = buf.getChannelData(0);
          let seed = 0x9e3779b9;
          for (let i = 0; i < length; i += 1) {
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
            data[i] = (seed / 0xffffffff) * 2 - 1;
          }
          noiseBuffer = buf;
        } catch {
          noiseBuffer = null;
        }
      }
      return ctx;
    } catch {
      return null;
    }
  }

  function tone(freq, duration, type = 'triangle', gainPeak = 0.06, freqEnd = null, delay = 0) {
    try {
      const ac = ensureContext();
      if (!ac) return;
      const start = ac.currentTime + delay;
      const osc = ac.createOscillator();
      const gain = ac.createGain();
      osc.type = type;
      osc.frequency.setValueAtTime(Math.max(30, freq), start);
      if (freqEnd !== null) {
        osc.frequency.exponentialRampToValueAtTime(Math.max(30, freqEnd), start + duration);
      }
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.linearRampToValueAtTime(gainPeak, start + Math.min(0.015, duration * 0.35));
      gain.gain.exponentialRampToValueAtTime(0.0001, start + duration);
      osc.connect(gain);
      gain.connect(ac.destination);
      osc.start(start);
      osc.stop(start + duration + 0.02);
    } catch {
      // Best-effort procedural audio never interrupts UI or simulation handlers.
    }
  }

  function noise(duration, filterFreq, gainPeak = 0.05, delay = 0, filterType = 'bandpass') {
    try {
      const ac = ensureContext();
      if (!ac || !noiseBuffer) return;
      const start = ac.currentTime + delay;
      const src = ac.createBufferSource();
      src.buffer = noiseBuffer;
      const filter = ac.createBiquadFilter();
      filter.type = filterType;
      filter.frequency.setValueAtTime(filterFreq, start);
      const gain = ac.createGain();
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.linearRampToValueAtTime(gainPeak, start + 0.01);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + duration);
      src.connect(filter);
      filter.connect(gain);
      gain.connect(ac.destination);
      src.start(start);
      src.stop(start + duration + 0.02);
    } catch {
      // Best-effort procedural audio never interrupts UI or simulation handlers.
    }
  }

  function shouldThrottle(cue, minMs) {
    const now = performance.now();
    const prev = lastCueTime.get(cue) || 0;
    if (now - prev < minMs) return true;
    lastCueTime.set(cue, now);
    return false;
  }

  function playCue(cue) {
    if (!enabled) return;
    try {
      switch (cue) {
        case 'step':
          if (shouldThrottle(cue, 140)) return;
          noise(0.035, 320, 0.025, 0, 'lowpass');
          break;
        case 'swim':
          if (shouldThrottle(cue, 180)) return;
          noise(0.09, 620, 0.04, 0, 'bandpass');
          tone(220, 0.06, 'sine', 0.025, 290);
          break;
        case 'splash':
          noise(0.16, 900, 0.07, 0, 'bandpass');
          tone(340, 0.11, 'sine', 0.04, 140);
          break;
        case 'mine_wood':
          tone(210, 0.055, 'triangle', 0.065, 130);
          break;
        case 'mine_stone':
          tone(460, 0.045, 'square', 0.042, 300);
          noise(0.035, 1800, 0.025);
          break;
        case 'break':
          tone(290, 0.07, 'triangle', 0.075, 510);
          break;
        case 'tool_break':
          tone(380, 0.08, 'sawtooth', 0.07, 150, 0);
          tone(210, 0.14, 'square', 0.06, 90, 0.07);
          break;
        case 'place':
          tone(240, 0.06, 'sine', 0.065, 350);
          break;
        case 'door_open':
          tone(260, 0.07, 'triangle', 0.055, 380, 0);
          tone(380, 0.06, 'triangle', 0.04, 310, 0.06);
          break;
        case 'craft':
          tone(523, 0.08, 'triangle', 0.07, 659, 0);
          tone(784, 0.12, 'triangle', 0.075, 1046, 0.08);
          break;
        case 'eat':
          tone(360, 0.055, 'sine', 0.065, 520, 0);
          tone(440, 0.07, 'sine', 0.065, 620, 0.07);
          break;
        case 'sleep':
          tone(330, 0.16, 'sine', 0.055, 262, 0);
          tone(262, 0.22, 'sine', 0.05, 220, 0.14);
          break;
        case 'meditate':
          tone(396, 0.22, 'sine', 0.05, 528, 0);
          tone(528, 0.28, 'sine', 0.045, 528, 0.12);
          break;
        case 'meditation_reward':
          tone(528, 0.11, 'triangle', 0.065, 660, 0);
          tone(660, 0.11, 'triangle', 0.065, 880, 0.09);
          tone(880, 0.18, 'sine', 0.07, 1056, 0.18);
          break;
        case 'warp':
          tone(260, 0.16, 'sine', 0.06, 680, 0);
          tone(520, 0.22, 'triangle', 0.065, 1040, 0.08);
          break;
        case 'hit_mob':
          tone(220, 0.07, 'sawtooth', 0.065, 95);
          break;
        case 'hurt':
          tone(190, 0.15, 'sawtooth', 0.08, 82);
          break;
        case 'dying':
          tone(240, 0.18, 'sawtooth', 0.07, 140, 0);
          tone(160, 0.26, 'sawtooth', 0.07, 72, 0.16);
          break;
        case 'revive':
          tone(330, 0.12, 'triangle', 0.06, 440, 0);
          tone(440, 0.14, 'triangle', 0.065, 659, 0.1);
          tone(659, 0.2, 'sine', 0.07, 880, 0.2);
          break;
        case 'coin':
          tone(988, 0.06, 'sine', 0.06, 1318, 0);
          tone(1318, 0.12, 'sine', 0.065, 1568, 0.05);
          break;
        case 'elevator':
          if (shouldThrottle(cue, 220)) return;
          tone(180, 0.14, 'sine', 0.04, 240);
          break;
        case 'train':
          if (shouldThrottle(cue, 200)) return;
          noise(0.08, 480, 0.04, 0, 'lowpass');
          tone(135, 0.09, 'triangle', 0.035, 118);
          break;
        case 'jetpack':
          if (shouldThrottle(cue, 120)) return;
          noise(0.11, 1350, 0.045, 0, 'bandpass');
          tone(165, 0.09, 'sawtooth', 0.025, 220);
          break;
        default:
          break;
      }
    } catch {
      // Ignore synthesis errors from hostile or unsupported Web Audio environments.
    }
  }

  return {
    unlock() {
      try {
        ensureContext();
      } catch {
        // Ignore unlock errors.
      }
    },
    setEnabled(next) {
      enabled = Boolean(next);
    },
    isEnabled() {
      return enabled;
    },
    playCues(cues) {
      if (!enabled || !Array.isArray(cues)) return;
      try {
        for (const cue of cues) {
          playCue(cue);
        }
      } catch {
        // Ignore cue playback errors.
      }
    },
  };
}
