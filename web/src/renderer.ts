/**
 * Presents engine frames on a canvas.
 *
 * The WebGL2 path adds what the engine leaves to the GPU: a bicubic upscale to
 * display resolution, bloom, the colour grade, dithering and the crossfade
 * between scenes. Bloom works at a fixed internal size, so a 4K still glows
 * exactly as wide as the preview it was exported from. Without WebGL2 the frame
 * is shown as rendered.
 */

export type RenderBackend = "webgl" | "canvas2d";

export type RenderMetrics = {
  uploadMs: number;
  drawMs: number;
};

export type Look = {
  /** Bloom strength, 0 to 1. */
  glow: number;
  /** Identifies the scene; a change starts a crossfade from the last frame. */
  scene: string;
};

export type Renderer = {
  readonly backend: RenderBackend;
  /** Size of the visible drawing buffer. Clears it, so present again after. */
  setOutputSize(width: number, height: number): void;
  draw(pixels: Uint8ClampedArray, width: number, height: number, look: Look): RenderMetrics;
  /** Draw the last frame again. Returns true while a crossfade is running. */
  present(): boolean;
  destroy(): void;
};

export type RendererOptions = {
  /** Crossfade length; 0 for stills. */
  fadeMs?: number;
  /** Called once a lost GPU context is back and a frame is needed. */
  onRestored?: () => void;
};

const BLOOM_HEIGHT = 196;
const BLOOM_LEVELS = 6;

export function createRenderer(canvas: HTMLCanvasElement, options: RendererOptions = {}): Renderer {
  const renderer = createGlRenderer(canvas, options) ?? createFlatRenderer(canvas);

  if (!renderer) {
    throw new Error("Neither WebGL2 nor 2D canvas is available.");
  }

  return renderer;
}

/** Linear 0..1 progress to an eased blend weight. */
export function fadeWeight(elapsedMs: number, fadeMs: number): number {
  if (fadeMs <= 0 || elapsedMs >= fadeMs) {
    return 1;
  }

  const t = Math.max(0, elapsedMs / fadeMs);
  return t * t * (3 - 2 * t);
}

function createFlatRenderer(canvas: HTMLCanvasElement): Renderer | null {
  const context = canvas.getContext("2d", { alpha: false });

  if (!context) {
    return null;
  }

  let image: ImageData | null = null;

  const present = () => {
    if (image) {
      context.putImageData(image, 0, 0);
    }
    return false;
  };

  return {
    backend: "canvas2d",
    // The canvas stays at frame size here and CSS does the scaling.
    setOutputSize() {},
    draw(pixels, width, height) {
      const started = performance.now();

      if (!image || image.width !== width || image.height !== height) {
        canvas.width = width;
        canvas.height = height;
        image = new ImageData(width, height);
      }

      image.data.set(pixels);
      const uploaded = performance.now();
      present();
      return { uploadMs: uploaded - started, drawMs: performance.now() - uploaded };
    },
    present,
    destroy() {
      image = null;
    }
  };
}

const VERTEX = `#version 300 es
out vec2 uv;
void main() {
  vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  uv = corner;
  gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}`;

const HEADER = `#version 300 es
precision highp float;
in vec2 uv;
out vec4 result;
`;

/** Bright parts of the frame, taken from a mip near the bloom's own size. */
const PREFILTER = `${HEADER}
uniform sampler2D uFrame;
uniform sampler2D uPrevious;
uniform float uMix;
void main() {
  vec3 c = mix(texture(uPrevious, uv).rgb, texture(uFrame, uv).rgb, uMix);
  float peak = max(c.r, max(c.g, c.b));
  result = vec4(c * smoothstep(0.32, 0.95, peak), 1.0);
}`;

const DOWN = `${HEADER}
uniform sampler2D uSource;
uniform vec2 uTexel;
void main() {
  vec3 c = texture(uSource, uv).rgb * 4.0;
  c += texture(uSource, uv + uTexel * vec2(-1.0, -1.0)).rgb;
  c += texture(uSource, uv + uTexel * vec2(1.0, -1.0)).rgb;
  c += texture(uSource, uv + uTexel * vec2(-1.0, 1.0)).rgb;
  c += texture(uSource, uv + uTexel * vec2(1.0, 1.0)).rgb;
  result = vec4(c / 8.0, 1.0);
}`;

const UP = `${HEADER}
uniform sampler2D uSource;
uniform vec2 uTexel;
void main() {
  vec3 c = texture(uSource, uv).rgb * 4.0;
  c += texture(uSource, uv + uTexel * vec2(-1.0, 0.0)).rgb * 2.0;
  c += texture(uSource, uv + uTexel * vec2(1.0, 0.0)).rgb * 2.0;
  c += texture(uSource, uv + uTexel * vec2(0.0, -1.0)).rgb * 2.0;
  c += texture(uSource, uv + uTexel * vec2(0.0, 1.0)).rgb * 2.0;
  c += texture(uSource, uv + uTexel * vec2(-1.0, -1.0)).rgb;
  c += texture(uSource, uv + uTexel * vec2(1.0, -1.0)).rgb;
  c += texture(uSource, uv + uTexel * vec2(-1.0, 1.0)).rgb;
  c += texture(uSource, uv + uTexel * vec2(1.0, 1.0)).rgb;
  result = vec4(c / 16.0, 1.0);
}`;

const COMPOSITE = `${HEADER}
uniform sampler2D uFrame;
uniform sampler2D uPrevious;
uniform sampler2D uBloom;
uniform float uMix;
uniform float uGlow;

// Catmull-Rom in nine bilinear taps: sharper than plain filtering when a low
// tier is stretched across a large display.
vec3 sharp(sampler2D image, vec2 at) {
  vec2 size = vec2(textureSize(image, 0));
  vec2 p = at * size;
  vec2 base = floor(p - 0.5) + 0.5;
  vec2 f = p - base;
  vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
  vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
  vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
  vec2 w3 = f * f * (-0.5 + 0.5 * f);
  vec2 w12 = w1 + w2;
  vec2 t0 = (base - 1.0) / size;
  vec2 t3 = (base + 2.0) / size;
  vec2 t12 = (base + w2 / w12) / size;
  vec3 c = textureLod(image, vec2(t0.x, t0.y), 0.0).rgb * w0.x * w0.y;
  c += textureLod(image, vec2(t12.x, t0.y), 0.0).rgb * w12.x * w0.y;
  c += textureLod(image, vec2(t3.x, t0.y), 0.0).rgb * w3.x * w0.y;
  c += textureLod(image, vec2(t0.x, t12.y), 0.0).rgb * w0.x * w12.y;
  c += textureLod(image, vec2(t12.x, t12.y), 0.0).rgb * w12.x * w12.y;
  c += textureLod(image, vec2(t3.x, t12.y), 0.0).rgb * w3.x * w12.y;
  c += textureLod(image, vec2(t0.x, t3.y), 0.0).rgb * w0.x * w3.y;
  c += textureLod(image, vec2(t12.x, t3.y), 0.0).rgb * w12.x * w3.y;
  c += textureLod(image, vec2(t3.x, t3.y), 0.0).rgb * w3.x * w3.y;
  return max(c, 0.0);
}

float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}

void main() {
  // The engine's first row is the top of the picture and GL's is the bottom.
  // This is the only pass that flips.
  vec2 at = vec2(uv.x, 1.0 - uv.y);
  vec3 c = sharp(uFrame, at);
  if (uMix < 1.0) {
    c = mix(sharp(uPrevious, at), c, uMix);
  }

  float energy = dot(c, vec3(0.299, 0.587, 0.114));
  c = mix(c, c * (0.92 + energy * 0.18), 0.35);
  c = max(mix(vec3(dot(c, vec3(0.213, 0.715, 0.072))), c, 1.18), 0.0);
  c = max((c - 0.5) * 1.05 + 0.5, 0.0);

  vec3 halo = texture(uBloom, at).rgb * uGlow;
  c = c + halo * (1.0 - min(c, 1.0) * 0.65);
  // Roll the shoulder off so glow brightens without clipping to flat colour.
  c = mix(c, 1.0 - exp(-c * 1.9), smoothstep(0.75, 1.6, max(c.r, max(c.g, c.b))));

  // Half a step of noise hides banding in the dark gradients.
  c += (hash(gl_FragCoord.xy) - 0.5) / 255.0;
  result = vec4(c, 1.0);
}`;

type Program = { handle: WebGLProgram; at(name: string): WebGLUniformLocation | null };
type Target = { texture: WebGLTexture; buffer: WebGLFramebuffer; width: number; height: number };
type FrameTexture = { texture: WebGLTexture; width: number; height: number };

type Resources = {
  prefilter: Program;
  down: Program;
  up: Program;
  composite: Program;
  frame: FrameTexture;
  previous: FrameTexture;
  bloom: Target[];
};

function createGlRenderer(canvas: HTMLCanvasElement, options: RendererOptions): Renderer | null {
  const gl = canvas.getContext("webgl2", {
    alpha: false,
    antialias: false,
    depth: false,
    stencil: false,
    powerPreference: "high-performance"
  });

  if (!gl) {
    return null;
  }

  const fadeMs = options.fadeMs ?? 0;
  let resources: Resources | null;

  try {
    resources = buildResources(gl);
  } catch (error) {
    // The canvas is now bound to WebGL and cannot fall back to 2D, so say why
    // rather than failing later with a blank picture.
    throw new Error(`The GPU could not build the renderer: ${String(error)}`);
  }

  let scene: string | null = null;
  let glow = 0;
  let fadeStarted = -Infinity;
  let hasFrame = false;

  const onLost = (event: Event) => {
    // Without this the browser never attempts to restore the context.
    event.preventDefault();
    resources = null;
    hasFrame = false;
  };

  const onRestored = () => {
    resources = buildResources(gl);
    scene = null;
    options.onRestored?.();
  };

  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onRestored);

  const present = () => {
    if (!resources || !hasFrame) {
      return false;
    }

    const weight = fadeWeight(performance.now() - fadeStarted, fadeMs);
    compose(gl, resources, canvas, glow, weight);
    return weight < 1;
  };

  return {
    backend: "webgl",
    setOutputSize(width, height) {
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
    },
    draw(pixels, width, height, look) {
      if (!resources) {
        return { uploadMs: 0, drawMs: 0 };
      }

      const started = performance.now();

      if (scene !== null && look.scene !== scene && fadeMs > 0) {
        // The frame on screen becomes the one to fade from.
        [resources.frame, resources.previous] = [resources.previous, resources.frame];
        fadeStarted = started;
      }

      scene = look.scene;
      glow = look.glow;
      upload(gl, resources.frame, pixels, width, height);
      ensureBloom(gl, resources, width / height);
      hasFrame = true;

      const uploaded = performance.now();
      present();
      return { uploadMs: uploaded - started, drawMs: performance.now() - uploaded };
    },
    present,
    destroy() {
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.removeEventListener("webglcontextrestored", onRestored);
      resources = null;
      // Browsers cap live contexts, so a one-off still must hand its own back.
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    }
  };
}

function buildResources(gl: WebGL2RenderingContext): Resources {
  // Needed to render into half-float targets; without it bloom uses 8 bits.
  gl.getExtension("EXT_color_buffer_float");
  gl.bindVertexArray(gl.createVertexArray());
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  gl.disable(gl.DEPTH_TEST);

  return {
    prefilter: createProgram(gl, PREFILTER),
    down: createProgram(gl, DOWN),
    up: createProgram(gl, UP),
    composite: createProgram(gl, COMPOSITE),
    frame: createFrameTexture(gl),
    previous: createFrameTexture(gl),
    bloom: []
  };
}

function createFrameTexture(gl: WebGL2RenderingContext): FrameTexture {
  const texture = createTexture(gl, gl.LINEAR_MIPMAP_LINEAR);
  // A single black texel, so sampling before the first upload is well defined.
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 255]));
  gl.generateMipmap(gl.TEXTURE_2D);
  return { texture, width: 1, height: 1 };
}

function createTexture(gl: WebGL2RenderingContext, minFilter: number): WebGLTexture {
  const texture = gl.createTexture();

  if (!texture) {
    throw new Error("no texture");
  }

  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, minFilter);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  return texture;
}

function upload(
  gl: WebGL2RenderingContext,
  target: FrameTexture,
  pixels: Uint8ClampedArray,
  width: number,
  height: number
) {
  gl.activeTexture(gl.TEXTURE0);
  gl.bindTexture(gl.TEXTURE_2D, target.texture);

  if (target.width !== width || target.height !== height) {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    target.width = width;
    target.height = height;
  } else {
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
  }

  gl.generateMipmap(gl.TEXTURE_2D);
}

function ensureBloom(gl: WebGL2RenderingContext, resources: Resources, aspect: number) {
  const width = Math.max(1, Math.round(BLOOM_HEIGHT * aspect));

  if (resources.bloom[0]?.width === width) {
    return;
  }

  for (const target of resources.bloom) {
    gl.deleteTexture(target.texture);
    gl.deleteFramebuffer(target.buffer);
  }

  const half = gl.getExtension("EXT_color_buffer_float") !== null;
  resources.bloom = Array.from({ length: BLOOM_LEVELS }, (_, level) => {
    const w = Math.max(2, width >> level);
    const h = Math.max(2, BLOOM_HEIGHT >> level);
    const texture = createTexture(gl, gl.LINEAR);

    if (half) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, w, h, 0, gl.RGBA, gl.HALF_FLOAT, null);
    } else {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    }

    const buffer = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, buffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
    return { texture, buffer, width: w, height: h };
  });
}

function compose(
  gl: WebGL2RenderingContext,
  resources: Resources,
  canvas: HTMLCanvasElement,
  glow: number,
  weight: number
) {
  const { prefilter, down, up, composite, frame, previous, bloom } = resources;

  const bind = (unit: number, texture: WebGLTexture) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, texture);
  };

  const into = (target: Target | null) => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, target?.buffer ?? null);
    gl.viewport(0, 0, target?.width ?? canvas.width, target?.height ?? canvas.height);
  };

  const filter = (program: Program, source: Target, target: Target) => {
    into(target);
    bind(0, source.texture);
    gl.uniform2f(program.at("uTexel"), 1 / source.width, 1 / source.height);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };

  if (glow > 0) {
    gl.useProgram(prefilter.handle);
    bind(0, frame.texture);
    bind(1, previous.texture);
    gl.uniform1i(prefilter.at("uPrevious"), 1);
    gl.uniform1f(prefilter.at("uMix"), weight);
    into(bloom[0]);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    gl.useProgram(down.handle);
    for (let level = 1; level < bloom.length; level += 1) {
      filter(down, bloom[level - 1], bloom[level]);
    }

    // Each level adds itself to the finer one above it.
    gl.useProgram(up.handle);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE);
    for (let level = bloom.length - 1; level > 0; level -= 1) {
      filter(up, bloom[level], bloom[level - 1]);
    }
    gl.disable(gl.BLEND);
  }

  gl.useProgram(composite.handle);
  bind(0, frame.texture);
  bind(1, previous.texture);
  bind(2, bloom[0].texture);
  gl.uniform1i(composite.at("uPrevious"), 1);
  gl.uniform1i(composite.at("uBloom"), 2);
  gl.uniform1f(composite.at("uMix"), weight);
  gl.uniform1f(composite.at("uGlow"), glow * 0.42);
  into(null);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
}

function createProgram(gl: WebGL2RenderingContext, fragment: string): Program {
  const handle = gl.createProgram();

  for (const [type, source] of [
    [gl.VERTEX_SHADER, VERTEX],
    [gl.FRAGMENT_SHADER, fragment]
  ] as const) {
    const shader = gl.createShader(type);

    if (!shader) {
      throw new Error("no shader");
    }

    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(handle, shader);
    gl.deleteShader(shader);
  }

  gl.linkProgram(handle);

  // A context lost mid-build reports failure too; the restore path rebuilds.
  if (!gl.getProgramParameter(handle, gl.LINK_STATUS) && !gl.isContextLost()) {
    throw new Error(gl.getProgramInfoLog(handle) ?? "link failed");
  }

  const locations = new Map<string, WebGLUniformLocation | null>();
  return {
    handle,
    at(name) {
      if (!locations.has(name)) {
        locations.set(name, gl.getUniformLocation(handle, name));
      }
      return locations.get(name) ?? null;
    }
  };
}
