/** Records the canvas to a video file, with sound if there is any to include. */

/** Longest clip, so a forgotten recording cannot fill memory. */
export const MAX_CLIP_MS = 60_000;

const CANDIDATES = [
  "video/mp4;codecs=avc1.640028,mp4a.40.2",
  "video/mp4",
  "video/webm;codecs=vp9,opus",
  "video/webm"
];

/** First container this browser can write; MP4 first because it plays anywhere. */
export function pickVideoType(supported: (type: string) => boolean): string | null {
  return CANDIDATES.find(supported) ?? null;
}

export function videoExtension(type: string): string {
  return type.startsWith("video/mp4") ? "mp4" : "webm";
}

export type Recording = {
  stop(): void;
  /** Resolves with the finished clip, however it was stopped. */
  done: Promise<{ blob: Blob; extension: string }>;
};

export function startRecording(canvas: HTMLCanvasElement, audio: MediaStreamTrack[]): Recording {
  const type =
    typeof MediaRecorder === "undefined" || typeof canvas.captureStream !== "function"
      ? null
      : pickVideoType((candidate) => MediaRecorder.isTypeSupported(candidate));

  if (!type) {
    throw new Error("This browser cannot record video.");
  }

  const stream = canvas.captureStream(60);
  // Clones, because stopping the recording must not end the live sound.
  audio.forEach((track) => stream.addTrack(track.clone()));
  const recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: 16_000_000 });
  const chunks: Blob[] = [];
  let timer = 0;

  const done = new Promise<{ blob: Blob; extension: string }>((resolve, reject) => {
    const finish = () => {
      window.clearTimeout(timer);
      stream.getTracks().forEach((track) => track.stop());
    };

    recorder.ondataavailable = (event) => {
      if (event.data.size > 0) {
        chunks.push(event.data);
      }
    };
    recorder.onstop = () => {
      finish();
      if (chunks.length === 0) {
        reject(new Error("The browser recorded nothing."));
      } else {
        resolve({ blob: new Blob(chunks, { type }), extension: videoExtension(type) });
      }
    };
    recorder.onerror = () => {
      finish();
      reject(new Error("The browser stopped the recording."));
    };
  });

  const stop = () => {
    if (recorder.state !== "inactive") {
      recorder.stop();
    }
  };

  recorder.start(1000);
  timer = window.setTimeout(stop, MAX_CLIP_MS);
  return { stop, done };
}
