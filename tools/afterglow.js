// Brings the presets of the website Afterglow over: node tools/afterglow.js <folder of the site>
// Writes src/afterglow.hlsl (the scenes, translated from GLSL), and assets/afterglow/scenes.bin (their colours and numbers).
const fs = require("fs"), path = require("path"), vm = require("vm");
const site = process.argv[2], read = f => fs.readFileSync(path.join(site, f), "utf8");
const app = read("app.js"), cut = (from, to) => app.slice(app.indexOf(from), app.indexOf(to, app.indexOf(from)));
const box = {};
vm.runInNewContext(`${read("data.js")}\n${read("scenes.js")}
const clamp = (x, a, b) => Math.min(b, Math.max(a, x)), mix = (a, b, t) => a + (b - a) * t;
${cut("const rgb = h", "function turned")}
${cut("function chance", "if (!gl)")}
box.scenes = SCENES.map(s => ({ s, colours: table(s), nums: numbers(s, 0) }));`, { box, Math, Float32Array, Uint8Array, Array });

// What HLSL says differently.
function hlsl(code) {
  code = code.replace(/\bfract\b/g, "frac").replace(/\bmix\b/g, "lerp").replace(/\bline\b/g, "line_").replace(/\bconst (?=float|vec)/g, "static const ").replace(/\bvec([234])\b/g, "float$1");
  // A vector made from a single number.
  let out = "";
  for (let i = 0; i < code.length;) {
    const m = /^float([234])\(/.exec(code.slice(i, i + 8));
    if (!m || /\w/.test(code[i - 1] || "")) { out += code[i++]; continue; }
    let deep = 1, one = true, j = i + m[0].length;
    for (; deep; j++) { const c = code[j]; if (c === "(" || c === "[") deep++; else if (c === ")" || c === "]") deep--; else if (c === "," && deep === 1) one = false; }
    const inside = hlsl(code.slice(i + m[0].length, j - 1));
    out += one ? `((float${m[1]})(${inside}))` : `float${m[1]}(${inside})`;
    i = j;
  }
  return out;
}

const all = box.scenes;
fs.writeFileSync("src/afterglow.hlsl", `// The presets of Afterglow, https://sharknado55.github.io/afterglow/, made by tools/afterglow.js from its scenes.js.
// Copyright (C) 2026 sharknado55, GNU General Public License, version 3.
// scene(p) gives linear light at p, where p.y runs from -1 at the top to 1 at the bottom. SCENE says which one is compiled.

cbuffer Numbers : register(b0) {
    float T, asp, px, seed;     // flowing time, width by height, one pixel, and what the grain begins with
    float2 M, at;               // where the pointer leans, and how far a tall screen is moved
    float grain, liquid;
    float2 spare;
    float4 W[28];
    float4 R[52];
};

Texture2D L : register(t0);
Texture2D F : register(t1);
SamplerState even : register(s0);

static const float TAU = 6.2831853;
static const float3 EMBER = float3(1., .30, .09);
float ss(float a, float b, float x) { return smoothstep(a, b, x); }
float gs(float x, float w) { x /= w; return exp(-x * x); }
float N(int k, float2 p) {
    float s = 0.;
    [unroll] for (int i = 0; i < 7; i++) { float3 w = W[k * 7 + i].xyz; s += sin(w.x * p.x + w.y * p.y + w.z + T * (float(i) - 3.) * .11); }
    return s * .3402;
}
float2 ax(float2 p, float deg) { float a = radians(deg), c = cos(a), s = sin(a); return float2(p.x * c + p.y * s, -p.x * s + p.y * c); }
float3 pal(float t) { return pow(abs(L.SampleLevel(even, float2(clamp(t, 0., 1.) * .999 + .0005, .5), 0.).rgb), 2.2); }

${all.map(({ s }, i) => `#${i ? "elif" : "if"} SCENE == ${i} // ${s.name}\n${hlsl(s.glsl).trim()}`).join("\n\n")}
#endif

float rnd(float2 p, float s) { float3 q = frac(p.xyx * .1031 + s); q += dot(q, q.yzx + 33.33); return frac((q.x + q.y) * q.z); }
float bell(float2 p, float s) { return (rnd(p, s) + rnd(p, s + .17) + rnd(p, s + .39) + rnd(p, s + .71) - 2.) * 1.73; }

float4 main(float4 place : SV_Position, float2 uv : TEXCOORD) : SV_Target {
    float2 p = float2((uv.x * 2. - 1.) * asp, 2. * uv.y - 1.);
    // The pointer pushes the picture around like water.
    p -= F.SampleLevel(even, uv, 0.).xy * liquid;
    p = p + M * .03 + at;
    float3 c = pow(saturate(scene(p)), 1. / 2.2);
    float l = dot(c, .3333);
    float2 spot = floor(place.xy);
    float3 g = bell(spot, seed) * .75 + float3(bell(spot, seed + 1.3), bell(spot, seed + 2.7), bell(spot, seed + 3.9)) * .35;
    return float4(c + g * grain * (.22 + .78 * sqrt(l) * (1.15 - .6 * l)) + (rnd(spot, seed + 5.1) - .5) / 255., 1.);
}
`);

const parts = [];
for (const { s, colours, nums } of all) {
  const W = new Float32Array(28 * 4); for (let i = 0; i < 28; i++) W.set(nums.W.slice(i * 3, i * 3 + 3), i * 4);
  parts.push(Buffer.from(new Float32Array([s.grain, s.at[0], s.at[1], 0]).buffer), Buffer.from(W.buffer), Buffer.from(new Float32Array(nums.R).buffer), Buffer.from(new Uint8Array(colours)));
}
fs.writeFileSync("assets/afterglow/scenes.bin", Buffer.concat(parts));
console.log(all.map(({ s }) => `("${s.id}", "${s.name}")`).join(", "), Buffer.concat(parts).length / all.length);
