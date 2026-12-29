import { clamp } from './math.js';
const { min, max, PI } = Math;

// Use the same point stream for both backends. Request a fresh frame on
// restore even when the user has disabled continuous motion.
export function createPainter(canvas, onRestore) {
  const gl = canvas.getContext('webgl', {
    alpha: true,
    antialias: false,
    depth: false,
    stencil: false,
    powerPreference: 'low-power',
  });
  if (!gl) return createCanvasPainter(canvas);
  return createGLPainter(canvas, gl, onRestore);
}

// Precompute lens blur and tint sprite banks lazily for light and dark schemes on 2D fallback.
function buildSprites(dark) {
  const sprites = [];
  for (let gloss = 0; gloss < 7; gloss++)
    for (let color = 0; color < 5; color++)
      for (let tier = 0; tier < 6; tier++) {
        const s = document.createElement('canvas');
        s.width = s.height = 32;
        const cs = s.getContext('2d'),
          v = color / 4,
          t = gloss / 6;
        const base = dark
          ? [212 + 5 * v, 210 - 37 * v, 205 - 101 * v]
          : [26 + 112 * v, 27 + 77 * v, 29 + 26 * v];
        const bright = dark
          ? [255, 254 - 16 * v, 250 - 49 * v]
          : [244 + 6 * v, 243 - 14 * v, 239 - 48 * v];
        const ink = 'rgb(' + base.map((a, j) => Math.round(a + (bright[j] - a) * t)) + ')';
        cs.fillStyle = ink;
        cs.beginPath();
        cs.arc(16, 16, 15.8, 0, PI * 2);
        cs.fill();
        cs.globalCompositeOperation = 'destination-in';
        const a = cs.createRadialGradient(16, 16, 0, 16, 16, 16);
        a.addColorStop(max(0, 0.95 - tier * 0.19), 'white');
        a.addColorStop(1, 'transparent');
        cs.fillStyle = a;
        cs.fillRect(0, 0, 32, 32);
        sprites.push(s);
      }
  return sprites;
}

function createCanvasPainter(canvas) {
  const c = canvas.getContext('2d');
  if (!c) return null;
  let lightSprites = null;
  let darkSprites = null;
  return (points, n, w, h, ratio, gloss, dark = false) => {
    const sprites = dark
      ? (darkSprites ??= buildSprites(true))
      : (lightSprites ??= buildSprites(false));
    c.setTransform(ratio, 0, 0, ratio, 0, 0);
    c.clearRect(0, 0, w, h);
    for (let i = 0; i < n * 6; i += 6) {
      const r = points[i + 2],
        f = points[i + 5],
        raw = r + 0.72 * f + 0.05;
      c.globalAlpha = clamp((points[i + 4] * r * r) / (r * r + 0.75 * f * f));
      c.drawImage(
        sprites[
          Math.round(gloss[i / 6] * 6) * 30 +
            Math.round(points[i + 3] * 4) * 6 +
            min(5, Math.round((6 * f) / r))
        ],
        points[i] - raw,
        points[i + 1] - raw,
        raw * 2,
        raw * 2,
      );
    }
  };
}

function createGLPainter(canvas, gl, onRestore) {
  let prog, buf, finish, size, ratioLoc, darkLoc;
  function compile(type, src) {
    let sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(sh));
    return sh;
  }
  function init() {
    const v = compile(
      gl.VERTEX_SHADER,
      `
    precision highp float;
    attribute vec3 pos;
    attribute vec3 paint;
    attribute float spec;
    uniform vec2 size;
    uniform float ratio;
    uniform float dark;
    varying vec4 tint;
    varying vec3 lens;
    void main(){
      float r=pos.z*ratio;
      float k=paint.z*ratio;
      float focus=sqrt(.32+2.35*k*k);
      float radius=sqrt(r*r+.29*k*k);
      float span=ceil(2.*(radius+focus+1.));
      gl_Position=vec4(pos.xy/size*vec2(2.,-2.)+vec2(-1.,1.),0.,1.);
      gl_PointSize=span;
      float vis=paint.y*r*r/(r*r+.67*k*k);
      vec3 inkLight=mix(vec3(26.,27.,29.),vec3(138.,104.,55.),paint.x);
      vec3 paperLight=mix(vec3(244.,243.,239.),vec3(250.,229.,191.),paint.x);
      vec3 inkDark=mix(vec3(212.,210.,205.),vec3(217.,173.,104.),paint.x);
      vec3 paperDark=mix(vec3(255.,254.,250.),vec3(255.,238.,201.),paint.x);
      vec3 ink=mix(inkLight,inkDark,dark);
      vec3 paper=mix(paperLight,paperDark,dark);
      tint=vec4(mix(ink,paper,spec)/255.,vis);
      lens=vec3(span,radius,focus);
    }`,
    );
    const f = compile(
      gl.FRAGMENT_SHADER,
      `
    precision mediump float;
    varying vec3 lens;
    varying vec4 tint;
    void main(){
       float d=length(gl_PointCoord-vec2(.5))*lens.x;
       float v=1.-smoothstep(lens.y-lens.z,lens.y+lens.z,d);
       float a=v*tint.w;
       gl_FragColor=vec4(tint.rgb*a,a);
    }`,
    );
    prog = gl.createProgram();
    gl.attachShader(prog, v);
    gl.attachShader(prog, f);
    gl.linkProgram(prog);
    gl.deleteShader(v);
    gl.deleteShader(f);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(prog));
    gl.useProgram(prog);
    buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    size = gl.getUniformLocation(prog, 'size');
    ratioLoc = gl.getUniformLocation(prog, 'ratio');
    darkLoc = gl.getUniformLocation(prog, 'dark');
    for (const [id, offset] of [
      ['pos', 0],
      ['paint', 12],
    ]) {
      const loc = gl.getAttribLocation(prog, id);
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc, 3, gl.FLOAT, false, 24, offset);
    }
    finish = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, finish);
    const spec = gl.getAttribLocation(prog, 'spec');
    gl.enableVertexAttribArray(spec);
    gl.vertexAttribPointer(spec, 1, gl.FLOAT, false, 4, 0);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0, 0, 0, 0);
  }
  init();
  canvas.addEventListener('webglcontextrestored', () => {
    init();
    onRestore();
  });
  return (points, n, w, h, ratio, gloss, dark = false) => {
    if (gl.isContextLost()) return;
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.uniform2f(size, w, h);
    gl.uniform1f(ratioLoc, ratio);
    gl.uniform1f(darkLoc, dark ? 1 : 0);
    gl.bindBuffer(gl.ARRAY_BUFFER, finish);
    gl.bufferData(gl.ARRAY_BUFFER, gloss.subarray(0, n), gl.STREAM_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, points.subarray(0, n * 6), gl.STREAM_DRAW);
    gl.drawArrays(gl.POINTS, 0, n);
  };
}
