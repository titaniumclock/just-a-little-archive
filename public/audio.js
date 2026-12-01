/**
 * 8-bit Web Audio API Chiptune Synthesizer
 * Synthesizes all melody notes, door knocks, slams, tuba stings,
 * and chocolate-sale victory fanfares with zero external audio files.
 */
export class ChiptuneAudio {
  constructor() {
    this.ctx = null;
    this.noiseBuf = null;
    this.muted = false;
  }

  ensureContext() {
    if (this.muted) return null;
    if (!this.ctx) {
      const AudioCtx = window.AudioContext || window.webkitAudioContext;
      if (!AudioCtx) return null;
      this.ctx = new AudioCtx();
      this.noiseBuf = this._createNoiseBuffer(this.ctx);
    }
    if (this.ctx.state === 'suspended') {
      this.ctx.resume().catch(() => {});
    }
    return this.ctx;
  }

  _createNoiseBuffer(ctx) {
    const len = Math.floor(ctx.sampleRate * 0.5);
    const buf = ctx.createBuffer(1, len, ctx.sampleRate);
    const data = buf.getChannelData(0);
    let val = 0;
    for (let i = 0; i < len; i++) {
      if (i % 4 === 0) val = Math.random() * 2 - 1;
      data[i] = val;
    }
    return buf;
  }

  playStart() {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const notes = [523.25, 659.25, 783.99, 1046.5];
    notes.forEach((freq, i) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'square';
      osc.frequency.setValueAtTime(freq, now + i * 0.065);
      gain.gain.setValueAtTime(0.09, now + i * 0.065);
      gain.gain.exponentialRampToValueAtTime(0.001, now + i * 0.065 + 0.14);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + i * 0.065);
      osc.stop(now + i * 0.065 + 0.15);
    });
  }

  playKnock(houseStyle) {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;

    const isMetal =
      houseStyle === 'submarine' ||
      houseStyle === 'anchor' ||
      houseStyle === 'bucket' ||
      houseStyle === 'treedome';
    const isStone = houseStyle === 'moai';
    const startFreq = isMetal ? 230 : isStone ? 120 : 170;
    const endFreq = isMetal ? 110 : isStone ? 52 : 70;

    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = isMetal ? 'square' : 'triangle';
    osc.frequency.setValueAtTime(startFreq, now);
    osc.frequency.exponentialRampToValueAtTime(endFreq, now + 0.075);
    gain.gain.setValueAtTime(isMetal ? 0.14 : 0.28, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.085);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.09);

    if (this.noiseBuf) {
      const src = ctx.createBufferSource();
      src.buffer = this.noiseBuf;
      const filter = ctx.createBiquadFilter();
      filter.type = 'bandpass';
      filter.frequency.setValueAtTime(isMetal ? 1400 : 850, now);
      filter.Q.setValueAtTime(2.5, now);
      const ng = ctx.createGain();
      ng.gain.setValueAtTime(0.15, now);
      ng.gain.exponentialRampToValueAtTime(0.001, now + 0.045);
      src.connect(filter);
      filter.connect(ng);
      ng.connect(ctx.destination);
      src.start(now);
      src.stop(now + 0.05);
    }
  }

  playDoorOpen(spooky) {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = spooky ? 'sawtooth' : 'square';
    if (spooky) {
      osc.frequency.setValueAtTime(140, now);
      osc.frequency.linearRampToValueAtTime(260, now + 0.14);
      osc.frequency.linearRampToValueAtTime(175, now + 0.28);
      gain.gain.setValueAtTime(0.07, now);
      gain.gain.exponentialRampToValueAtTime(0.001, now + 0.30);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + 0.31);
    } else {
      osc.frequency.setValueAtTime(190, now);
      osc.frequency.linearRampToValueAtTime(340, now + 0.11);
      osc.frequency.linearRampToValueAtTime(290, now + 0.17);
      gain.gain.setValueAtTime(0.07, now);
      gain.gain.exponentialRampToValueAtTime(0.001, now + 0.18);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + 0.19);
    }
  }

  playMetronome(accent) {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'triangle';
    osc.frequency.setValueAtTime(accent ? 740 : 540, now);
    gain.gain.setValueAtTime(0.09, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.05);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.055);
  }

  playSingNote(noteDef, grade) {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const dur = noteDef.dur;

    if (grade === 'perfect') {
      const lead = ctx.createOscillator();
      const leadGain = ctx.createGain();
      lead.type = 'square';
      lead.frequency.setValueAtTime(noteDef.freq, now);

      const harm = ctx.createOscillator();
      const harmGain = ctx.createGain();
      harm.type = 'triangle';
      harm.frequency.setValueAtTime(noteDef.freq * 0.5, now);

      if (noteDef.vibrato) {
        const lfo = ctx.createOscillator();
        const lfoGain = ctx.createGain();
        lfo.frequency.setValueAtTime(6.5, now);
        lfoGain.gain.setValueAtTime(7.5, now);
        lfo.connect(lfoGain);
        lfoGain.connect(lead.frequency);
        lfo.start(now + 0.08);
        lfo.stop(now + dur + 0.05);
      }

      leadGain.gain.setValueAtTime(0.001, now);
      leadGain.gain.linearRampToValueAtTime(0.12, now + 0.02);
      leadGain.gain.setValueAtTime(0.11, now + dur * 0.72);
      leadGain.gain.exponentialRampToValueAtTime(0.001, now + dur);

      harmGain.gain.setValueAtTime(0.001, now);
      harmGain.gain.linearRampToValueAtTime(0.18, now + 0.025);
      harmGain.gain.exponentialRampToValueAtTime(0.001, now + dur);

      lead.connect(leadGain);
      leadGain.connect(ctx.destination);
      harm.connect(harmGain);
      harmGain.connect(ctx.destination);

      lead.start(now);
      lead.stop(now + dur + 0.02);
      harm.start(now);
      harm.stop(now + dur + 0.02);
    } else if (grade === 'good') {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'square';
      osc.frequency.setValueAtTime(noteDef.freq * 1.015, now);
      osc.frequency.linearRampToValueAtTime(noteDef.freq, now + 0.09);
      gain.gain.setValueAtTime(0.10, now);
      gain.gain.exponentialRampToValueAtTime(0.001, now + dur * 0.92);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + dur);
    } else if (grade === 'off') {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sawtooth';
      osc.frequency.setValueAtTime(noteDef.freq * 1.28, now);
      osc.frequency.setValueAtTime(noteDef.freq * 1.46, now + 0.06);
      osc.frequency.exponentialRampToValueAtTime(noteDef.freq * 0.72, now + 0.30);
      gain.gain.setValueAtTime(0.13, now);
      gain.gain.exponentialRampToValueAtTime(0.001, now + 0.34);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + 0.35);
    } else {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'triangle';
      osc.frequency.setValueAtTime(210, now);
      osc.frequency.exponentialRampToValueAtTime(125, now + 0.14);
      gain.gain.setValueAtTime(0.10, now);
      gain.gain.exponentialRampToValueAtTime(0.001, now + 0.15);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + 0.16);
    }
  }

  playChocolateSold() {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    // Retro coin chime + triumphant 8-bit fanfare!
    const seq = [
      { f: 987.77, t: 0.0, d: 0.08 },   // B5 coin
      { f: 1318.51, t: 0.08, d: 0.18 }, // E6 coin
      { f: 523.25, t: 0.28, d: 0.11 },  // C5
      { f: 659.25, t: 0.39, d: 0.11 },  // E5
      { f: 783.99, t: 0.50, d: 0.11 },  // G5
      { f: 1046.5, t: 0.62, d: 0.36 },  // C6!
    ];
    seq.forEach((n) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'square';
      osc.frequency.setValueAtTime(n.f, now + n.t);
      gain.gain.setValueAtTime(0.11, now + n.t);
      gain.gain.exponentialRampToValueAtTime(0.001, now + n.t + n.d);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + n.t);
      osc.stop(now + n.t + n.d + 0.02);
    });
  }

  playDoorSlam(extraHard) {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime;

    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'triangle';
    osc.frequency.setValueAtTime(extraHard ? 155 : 125, now);
    osc.frequency.exponentialRampToValueAtTime(28, now + 0.22);
    gain.gain.setValueAtTime(extraHard ? 0.45 : 0.36, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.24);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.25);

    if (this.noiseBuf) {
      const src = ctx.createBufferSource();
      src.buffer = this.noiseBuf;
      const filter = ctx.createBiquadFilter();
      filter.type = 'lowpass';
      filter.frequency.setValueAtTime(extraHard ? 1400 : 1000, now);
      filter.frequency.exponentialRampToValueAtTime(180, now + 0.19);
      const ng = ctx.createGain();
      ng.gain.setValueAtTime(extraHard ? 0.34 : 0.26, now);
      ng.gain.exponentialRampToValueAtTime(0.001, now + 0.21);
      src.connect(filter);
      filter.connect(ng);
      ng.connect(ctx.destination);
      src.start(now);
      src.stop(now + 0.22);
    }
  }

  playTuba(variant) {
    const ctx = this.ensureContext();
    if (!ctx) return;
    const now = ctx.currentTime + 0.14;

    const seq =
      variant === 'disaster'
        ? [
            { f: 116.54, t: 0.0, d: 0.17 },
            { f: 103.83, t: 0.18, d: 0.17 },
            { f: 77.78, t: 0.36, d: 0.48 },
          ]
        : variant === 'dramatic'
        ? [
            { f: 110.0, t: 0.0, d: 0.16 },
            { f: 98.0, t: 0.18, d: 0.16 },
            { f: 73.42, t: 0.36, d: 0.56 },
          ]
        : [
            { f: 98.0, t: 0.0, d: 0.18 },
            { f: 73.42, t: 0.20, d: 0.44 },
          ];

    seq.forEach((n) => {
      const osc = ctx.createOscillator();
      const sub = ctx.createOscillator();
      const filter = ctx.createBiquadFilter();
      const gain = ctx.createGain();

      osc.type = 'sawtooth';
      sub.type = 'triangle';
      osc.frequency.setValueAtTime(n.f, now + n.t);
      sub.frequency.setValueAtTime(n.f, now + n.t);
      if (n.d > 0.35) {
        osc.frequency.linearRampToValueAtTime(n.f * 0.94, now + n.t + n.d);
        sub.frequency.linearRampToValueAtTime(n.f * 0.94, now + n.t + n.d);
      }

      filter.type = 'lowpass';
      filter.frequency.setValueAtTime(480, now + n.t);
      filter.Q.setValueAtTime(2.0, now + n.t);

      gain.gain.setValueAtTime(0.001, now + n.t);
      gain.gain.linearRampToValueAtTime(0.24, now + n.t + 0.03);
      gain.gain.setValueAtTime(0.20, now + n.t + n.d * 0.72);
      gain.gain.exponentialRampToValueAtTime(0.001, now + n.t + n.d);

      osc.connect(filter);
      sub.connect(filter);
      filter.connect(gain);
      gain.connect(ctx.destination);

      osc.start(now + n.t);
      osc.stop(now + n.t + n.d + 0.02);
      sub.start(now + n.t);
      sub.stop(now + n.t + n.d + 0.02);
    });
  }
}
