/**
 * Plays the instrument from a MIDI controller.
 *
 * There is nothing to configure. The first four knobs to be turned take over
 * the four sliders in order, and that pairing is remembered on this device.
 * Notes pick scenes.
 */

export const KNOB_TARGETS = ["intensity", "speed", "hue", "glow"] as const;
export type KnobTarget = (typeof KNOB_TARGETS)[number];

/** Turned knobs and where each now stands, from 0 to 1. */
export type KnobValues = Partial<Record<KnobTarget, number>>;

export type MidiEvents = {
  /** At most once a frame, however fast a controller talks. */
  onKnobs(values: KnobValues): void;
  /** A knob has just taken over this slider. */
  onPaired(target: KnobTarget): void;
  /** Notes above the lowest pad; negative for the keys below it. */
  onNote(offset: number): void;
  /** Names of the connected controllers, at the start and at every change. */
  onInputs(names: string[]): void;
};

const KEY = "starforge.midi.v1";

/** Where most pad controllers start. */
const LOWEST_PAD = 36;

/**
 * Controller numbers that are not knobs: bank select, parameter numbers, and
 * the channel mode messages from 120 up. Devices send these on their own.
 */
const isKnob = (number: number) =>
  number !== 0 && number !== 32 && !(number >= 98 && number <= 101) && number < 120;

export function createMidi(
  events: MidiEvents,
  store: Pick<Storage, "getItem" | "setItem"> | null,
  schedule: (flush: () => void) => void = (flush) => void requestAnimationFrame(flush)
) {
  /** `channel:number` of each paired knob, in the order of `KNOB_TARGETS`. */
  let knobs = read(store);
  let turned: KnobValues | null = null;

  const write = () => {
    try {
      store?.setItem(KEY, JSON.stringify(knobs));
    } catch {
      // Storage is full or blocked, so the pairing lasts for this visit only.
    }
  };

  const turn = (knob: string, value: number) => {
    let slot = knobs.indexOf(knob);

    if (slot === -1) {
      if (knobs.length === KNOB_TARGETS.length) {
        return;
      }

      slot = knobs.push(knob) - 1;
      write();
      events.onPaired(KNOB_TARGETS[slot]);
    }

    if (!turned) {
      turned = {};
      schedule(() => {
        const values = turned ?? {};
        turned = null;
        events.onKnobs(values);
      });
    }

    turned[KNOB_TARGETS[slot]] = value;
  };

  const receive = ({ data }: MIDIMessageEvent) => {
    if (!data || data.length < 3) {
      return;
    }

    const [status, number, value] = data;
    const kind = status & 0xf0;

    // A note-on with no velocity is how many keyboards say note-off.
    if (kind === 0x90 && value > 0) {
      events.onNote(number - LOWEST_PAD);
    } else if (kind === 0xb0 && isKnob(number)) {
      turn(`${status & 0x0f}:${number}`, value / 127);
    }
  };

  return {
    /** Ask for access and start listening. Rejects if it is refused. */
    async connect() {
      const access = await navigator.requestMIDIAccess();
      const attach = () => {
        const inputs = [...access.inputs.values()].filter((input) => input.state === "connected");

        for (const input of inputs) {
          input.onmidimessage = receive;
        }

        events.onInputs(inputs.map((input) => input.name ?? "MIDI controller"));
      };
      access.onstatechange = attach;
      attach();
    },
    /** Free the sliders, so the next knobs turned pair afresh. */
    forget() {
      knobs = [];
      write();
    }
  };
}

function read(store: Pick<Storage, "getItem"> | null): string[] {
  try {
    const saved: unknown = JSON.parse(store?.getItem(KEY) ?? "[]");
    return Array.isArray(saved)
      ? saved.filter((knob): knob is string => typeof knob === "string").slice(0, KNOB_TARGETS.length)
      : [];
  } catch {
    return [];
  }
}
