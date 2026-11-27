let ctx: AudioContext | null = null;
let enabled = true;

export const setSounds = (on: boolean) => {
  enabled = on;
};

function tone(freqs: number[], step = 0.085, type: OscillatorType = 'sine', peak = 0.05) {
  if (!enabled) return;
  ctx ??= new AudioContext();
  const ac = ctx;
  const t0 = ac.currentTime + 0.01;
  freqs.forEach((f, i) => {
    const o = ac.createOscillator();
    const g = ac.createGain();
    const s = t0 + i * step;
    o.type = type;
    o.frequency.setValueAtTime(f, s);
    g.gain.setValueAtTime(0, s);
    g.gain.linearRampToValueAtTime(peak, s + 0.012);
    g.gain.exponentialRampToValueAtTime(0.0001, s + step * 1.8);
    o.connect(g).connect(ac.destination);
    o.start(s);
    o.stop(s + step * 2);
  });
}

export const cue = {
  start: () => tone([587, 880]),
  stop: () => tone([880, 587]),
  sent: () => tone([1047], 0.07),
  done: () => tone([784, 1047, 1319], 0.08, 'sine', 0.04),
  error: () => tone([247, 208], 0.13, 'triangle', 0.045),
};
