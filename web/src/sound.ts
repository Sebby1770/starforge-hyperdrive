/**
 * Sound in and sound out.
 *
 * One source at a time: a generative synth voiced by the current seed and flux,
 * or something to listen to (the microphone, or a track the visitor picks) that
 * drives the picture. Nothing runs, and no AudioContext exists, until a source
 * is chosen. Microphone audio is analysed in the page and never played, recorded
 * or sent anywhere.
 */

export type SoundSource = "off" | "synth" | "mic" | "track";

export type Pulse = {
  /** Low-end energy relative to its own recent peak, 0 to 1. */
  bass: number;
  /** Overall level relative to its own recent peak, 0 to 1. */
  level: number;
};

export type Soundscape = {
  readonly source: SoundSource;
  select(source: SoundSource, track?: File): Promise<void>;
  /** Voice the synth from the picture. */
  follow(flux: number, seed: number): void;
  /** What the picture should react to right now. Silent unless listening. */
  pulse(): Pulse;
  /** Audio to put on a recording, or null if there is none to include. */
  recordingTracks(): MediaStreamTrack[];
};

const SILENT: Pulse = { bass: 0, level: 0 };
const FFT_SIZE = 1024;

/** Mean energy of an analyser's low bins and of the whole range, 0 to 1. */
export function measureSpectrum(bins: Uint8Array, sampleRate: number): Pulse {
  if (bins.length === 0) {
    return SILENT;
  }

  const hzPerBin = sampleRate / 2 / bins.length;
  const lowBins = Math.max(1, Math.min(bins.length, Math.round(160 / hzPerBin)));
  let low = 0;
  let all = 0;

  bins.forEach((value, index) => {
    all += value;
    if (index < lowBins) {
      low += value;
    }
  });

  return { bass: low / lowBins / 255, level: all / bins.length / 255 };
}

/**
 * Turns raw energy into a beat-shaped 0..1 signal.
 *
 * Levels are read against a slowly falling peak, so a quiet room and a loud
 * track both use the full range. Attack is instant and release is gradual, which
 * is what makes a kick drum look like one.
 */
export function createFollower() {
  let peak = 0.08;
  let held = 0;

  return (value: number): number => {
    peak = Math.max(0.08, value, peak * 0.998);
    const relative = value / peak;
    held = Math.max(relative * relative, held * 0.88);
    return held;
  };
}

/** Five notes of a pentatonic scale on a root chosen by the seed, in hertz. */
export function scaleForSeed(seed: number): number[] {
  const root = 55 * 2 ** ((seed % 12) / 12);
  const minor = Math.floor(seed / 12) % 2 === 0;
  const steps = minor ? [0, 3, 5, 7, 10] : [0, 2, 4, 7, 9];
  return steps.map((step) => root * 2 ** (step / 12));
}

export function createSoundscape(): Soundscape {
  let context: AudioContext | null = null;
  let source: SoundSource = "off";
  let stop: () => void = () => {};
  let analyser: AnalyserNode | null = null;
  let recordTap: MediaStreamAudioDestinationNode | null = null;
  let synth: ReturnType<typeof startSynth> | null = null;
  let followBass = createFollower();
  let followLevel = createFollower();
  let bins = new Uint8Array(0);
  // Rises with every choice, so a slow permission prompt cannot switch the
  // source on after the visitor has already picked something else.
  let request = 0;

  const release = () => {
    stop();
    stop = () => {};
    synth = null;
    analyser = null;
    recordTap = null;
    source = "off";
  };

  return {
    get source() {
      return source;
    },

    async select(next, track) {
      request += 1;
      const current = request;
      release();

      if (next === "off") {
        await context?.suspend();
        return;
      }

      context ??= new AudioContext();
      const ctx = context;
      await ctx.resume();

      if (next === "synth") {
        if (current !== request) {
          return;
        }

        recordTap = ctx.createMediaStreamDestination();
        synth = startSynth(ctx, [ctx.destination, recordTap]);
        stop = synth.stop;
        source = next;
        return;
      }

      const listen = ctx.createAnalyser();
      listen.fftSize = FFT_SIZE;
      listen.smoothingTimeConstant = 0.55;

      if (next === "mic") {
        if (!navigator.mediaDevices?.getUserMedia) {
          throw new Error("This browser offers no microphone access here.");
        }

        const stream = await navigator.mediaDevices.getUserMedia({
          audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false }
        });

        if (current !== request) {
          stream.getTracks().forEach((item) => item.stop());
          return;
        }

        const input = ctx.createMediaStreamSource(stream);
        input.connect(listen);
        stop = () => {
          input.disconnect();
          stream.getTracks().forEach((item) => item.stop());
        };
      } else {
        if (!track) {
          throw new Error("Choose an audio file first.");
        }

        const url = URL.createObjectURL(track);
        const player = new Audio(url);
        player.loop = true;
        const input = ctx.createMediaElementSource(player);
        const tap = ctx.createMediaStreamDestination();
        input.connect(listen);
        input.connect(ctx.destination);
        input.connect(tap);
        const quit = () => {
          player.pause();
          input.disconnect();
          URL.revokeObjectURL(url);
        };

        try {
          await player.play();
        } catch {
          quit();
          throw new Error("That file could not be played.");
        }

        if (current !== request) {
          quit();
          return;
        }

        recordTap = tap;
        stop = quit;
      }

      analyser = listen;
      bins = new Uint8Array(listen.frequencyBinCount);
      followBass = createFollower();
      followLevel = createFollower();
      source = next;
    },

    follow(flux, seed) {
      synth?.follow(flux, seed);
    },

    pulse() {
      if (!analyser || !context) {
        return SILENT;
      }

      analyser.getByteFrequencyData(bins);
      const raw = measureSpectrum(bins, context.sampleRate);
      return { bass: followBass(raw.bass), level: followLevel(raw.level) };
    },

    recordingTracks() {
      return recordTap?.stream.getAudioTracks() ?? [];
    }
  };
}

/** A slow drone under sparse, echoing bells. */
function startSynth(ctx: AudioContext, outputs: AudioNode[]) {
  const master = ctx.createGain();
  master.gain.value = 0;
  master.gain.setTargetAtTime(0.3, ctx.currentTime, 0.8);
  const limiter = ctx.createDynamicsCompressor();
  master.connect(limiter);
  outputs.forEach((output) => limiter.connect(output));

  const warmth = ctx.createBiquadFilter();
  warmth.type = "lowpass";
  warmth.frequency.value = 320;
  warmth.Q.value = 1.2;
  warmth.connect(master);

  // Two repeats feeding each other, slightly apart, stand in for a reverb.
  const echo = ctx.createDelay(2);
  echo.delayTime.value = 0.61;
  const feedback = ctx.createGain();
  feedback.gain.value = 0.55;
  const dull = ctx.createBiquadFilter();
  dull.type = "lowpass";
  dull.frequency.value = 1800;
  echo.connect(dull).connect(feedback).connect(echo);
  echo.connect(master);

  const voices = [0, 0, 3, 3].map((degree, index) => {
    const oscillator = ctx.createOscillator();
    oscillator.type = index % 2 === 0 ? "sawtooth" : "triangle";
    oscillator.detune.value = [-7, 6, -4, 9][index];
    const gain = ctx.createGain();
    gain.gain.value = 0.13;
    oscillator.connect(gain).connect(warmth);
    oscillator.start();
    return { oscillator, degree, octave: index > 1 ? 2 : 1 };
  });

  let flux = 0.3;
  let seed: number | null = null;
  let scale = scaleForSeed(0);

  const bell = () => {
    const now = ctx.currentTime;
    const note = scale[Math.floor(Math.random() * scale.length)] * 2 ** (2 + Math.floor(Math.random() * 3));
    const tone = ctx.createOscillator();
    tone.frequency.value = note;
    const shape = ctx.createGain();
    shape.gain.setValueAtTime(0, now);
    shape.gain.linearRampToValueAtTime(0.09 + flux * 0.08, now + 0.012);
    shape.gain.exponentialRampToValueAtTime(0.0001, now + 2.4);
    tone.connect(shape);
    shape.connect(master);
    shape.connect(echo);
    tone.start(now);
    tone.stop(now + 2.5);
    // Brighter pictures play more notes.
    timer = window.setTimeout(bell, (2600 - Math.min(1, flux) * 1900) * (0.6 + Math.random() * 0.8));
  };
  let timer = window.setTimeout(bell, 900);

  return {
    follow(nextFlux: number, nextSeed: number) {
      flux = Number.isFinite(nextFlux) ? Math.max(0, Math.min(1.6, nextFlux)) : 0;
      warmth.frequency.setTargetAtTime(220 + flux * 1500, ctx.currentTime, 0.4);

      if (nextSeed !== seed) {
        seed = nextSeed;
        scale = scaleForSeed(nextSeed);
        for (const voice of voices) {
          voice.oscillator.frequency.setTargetAtTime(
            scale[voice.degree] * voice.octave,
            ctx.currentTime,
            0.35
          );
        }
      }
    },
    stop() {
      window.clearTimeout(timer);
      master.gain.cancelScheduledValues(ctx.currentTime);
      master.gain.setTargetAtTime(0, ctx.currentTime, 0.05);
      voices.forEach(({ oscillator }) => oscillator.stop(ctx.currentTime + 0.3));
      window.setTimeout(() => limiter.disconnect(), 400);
    }
  };
}
