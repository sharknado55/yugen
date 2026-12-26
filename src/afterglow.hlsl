// The presets of Afterglow, https://sharknado55.github.io/afterglow/, made by tools/afterglow.js from its scenes.js.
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

#if SCENE == 0 // Halo
float lit(float2 p) {
  float n = N(0, p), d = .8 * p.x - .6 * p.y + .16 * n + .24 * sin(T * .33);
  float b = gs(d + .10, .40) + .50 * gs(d + 1.35, .26) + .60 * gs(d - 1.05, .24);
  return .05 + b * (.72 + .28 * sin(2.4 * p.x + 3.1 * p.y + n + T * .4));
}
float3 scene(float2 p) {
  float2 c = float2(1.32, .78) + M * .10 + .03 * float2(sin(T * .23), cos(T * .31)), d = p - c;
  float r = length(d) + 1e-4, P = .235, q = r / P, i = floor(q), s = q - i, t = s - .5;
  float2 u = d / r; float3 o = ((float3)(0.));
  float glow = clamp(.45 + .75 * (u.x * .8 - u.y * .6), 0., 1.2);
  for (int ch = 0; ch < 3; ch++) {
    float k = ch == 0 ? -.055 : ch == 1 ? 0. : .06;
    float rr = (i + .5) * P + (t * (2. + 4. * t * t) + k * (1. + 5. * t * t)) * P * 1.25 + .05 * sin(1.9 * i + T * .5);
    float v = lit(c + u * rr);
    v *= (.50 + .62 * pow(s, 1.5)) * (1. - .55 * gs(s, .10));
    v += gs(1. - s, .035) * (.10 + .60 * glow * v);
    o[ch] = pal(v)[ch];
  }
  float w = .8 * p.x - .6 * p.y + .24 * sin(T * .33);
  return o + EMBER * gs(s - .93, .035) * (gs(w + .62, .13) * .28 + gs(w - .62, .11) * .22);
}

#elif SCENE == 1 // Strand
float3 scene(float2 p) {
  float2 q = ax(p, -14.); float a = q.x, b = q.y, n = N(0, p), v = .10 * gs(b, .8) * (1. + .5 * n), em = 0.;
  for (int k = 0; k < 3; k++) {
    float4 e = R[k * 2], g = R[k * 2 + 1];
    float ph = g.y + T * .16 * (k == 1 ? -1. : 1.);
    float mid = e.x + e.y * sin(e.z * a + ph * 2.), slope = e.y * e.z * cos(e.z * a + ph * 2.);
    float sp = e.w * cos(g.x * a + ph + .35 * sin(1.2 * a)), w = sqrt(sp * sp + .0009), t = (b - mid) / w;
    float t2 = t + .10 * sin(2.6 * a + 2. * t + ph);
    float ins = 1. - ss(.86, 1., abs(t));
    float d = abs(frac(t2 * g.z * .5) - .5) * 2. * w / g.z / sqrt(1. + slope * slope);
    float depth = .35 + .65 * (.5 + .5 * sin(2.2 * t + 1.5 * a + ph + T * .5)), press = clamp(.10 / w, .25, 2.2);
    float lw = max(.0015, px * .55);
    float line_ = gs(d, lw) * .0015 / lw + .16 * gs(d, .006);
    v += g.w * ins * depth * (line_ * (.42 + .34 * press) + .16 * press + .05);
    v += g.w * .20 * press * exp(-abs(b - mid) / (w + .05) * 1.6);
    em += g.w * line_ * ins * ss(.62, .95, -t * sign(sp)) * .42;
  }
  v *= 1. - .45 * ss(1.1, 2., abs(p.x));
  return pal(v) + em * EMBER;
}

#elif SCENE == 2 // Burner
float3 scene(float2 p) {
  float2 q = ax(p, -24.); float a = q.x, u = (a + 2.05) / 4., up = clamp(u, 0., 2.);
  float2 roll = p - float2(T * .35, -T * .16);
  float b = q.y - .03 + (.022 * N(0, roll) + .012 * N(1, roll)) * pow(min(up, 1.), 1.3) * 2.;
  float c = (a + 1.62) / (.60 + .05 * u) - .06 * sin(T * .7), cell = c - floor(c + .5);
  float fade = exp(-1.15 * up) * (1. + .06 * sin(T * 7. + c) + .04 * sin(T * 11.3));
  float w = .27 * (1. + .13 * cos(TAU * cell)) * max(1. + .55 * u, .3), e = abs(b) / w, th = 0.;
  for (int i = 0; i < 4; i++) th += R[i].z * sin(R[i].x * b / (1. + .8 * up) + R[i].y + 1.5 * sin(1.3 * a + R[i].x - T * (1.2 + .3 * float(i))));
  float body = 1. / (1. + exp((e - .95) * 6.));
  float v = body * (.36 + .07 * th) * (.5 + .5 * fade) + .30 * gs(e, 1.75) * (1. + .25 * th) + .22 * gs(e - .97, .10) * (.6 + .4 * fade);
  float x = abs(e - 1.75 * abs(cell));
  v += (.10 * gs(x, .09) + .17 * gs(x, .30)) * body * fade;
  float dia = sqrt(cell * cell * 6.25 + .004) + sqrt(e * e * 5.29 + .004);
  v += fade * (.50 * exp(-pow(dia / .62, 2.4)) + .36 * exp(-dia)) + .16 * gs(e, .20) * fade;
  v *= 1. - .55 * ss(.75, 1.15, u);
  float em = gs(e - 1.10, .13) * clamp(.30 + .5 * th, 0., 1.) * ss(.35, .9, u) * .20 + gs(e - .55, .22) * gs(abs(cell) - .5, .13) * fade * .10;
  return pal(v) + em * EMBER;
}

#elif SCENE == 3 // Nacre
float hill(float2 p) {
  float2 q = p + .50 * float2(N(0, p), N(1, p + 3.));
  q += .22 * float2(sin(2.3 * q.y + T * .21), cos(2.6 * q.x - T * .17));
  return N(2, q) + .20 * N(3, q);
}
float3 scene(float2 p) {
  p = ax(p, 24.) * float2(1.25, 2.3); float e = .01, h = hill(p);
  float2 g = float2(hill(p + float2(e, 0.)) - h, hill(p + float2(0., e)) - h) / e;
  float3 n = normalize(float3(-g * .55, 1.));
  float side = dot(n.xy, normalize(float2(-.5, -.8)));
  float t = .55 * h + .30 * side + .07 * p.x + T * .02;
  float3 film = pal(frac(t)), under = pal(frac(t + .18));
  float lit = ss(-.45, .55, side);
  float spec = pow(clamp(dot(n, normalize(float3(-.46, -.62, .64))), 0., 1.), 34.);
  float line_ = gs(frac(t) - .47, .010) * lit;
  return film * (.10 + 1.05 * lit) + under * .22 * ss(.1, .8, -side) + (film * 1.1 + ((float3)(.03))) * (spec * .42 + line_ * .30);
}

#elif SCENE == 4 // Ribbon
float hair(float t, float c, float w) { return gs(t - c, w) + .25 * (t < c ? gs(t - c, w * 9.) : 0.); }
float3 scene(float2 p) {
  float w1 = N(0, p), w2 = N(1, p); float2 q = ax(p, 37.); float a = q.x + .10 * N(2, p), b = q.y;
  float ph = 5. * b + 1.25 * w1 + .5 * a + T * .22, fp = ph + .22 * sin(ph);
  float h = a + (.80 + .30 * w2) * sin(fp) + .26 * w1;
  float t = h * (.46 + .05 * w2) + .17 * N(3, p) + .10 + .085 * sin(.5 * ph + 1.3 * a + 1.5 * w2) - T * .03;
  float tip = gs(cos(fp), .36);
  t += .0035 * sin(95. * t + 6. * w2) * gs(sin(1.7 * w1 + 2.2 * t), .5);
  float f = frac(t), m = .012 * w1;
  float l = .9 * hair(f, .405 + m, .0022) + .5 * hair(f, .455 + m, .0016) + .6 * hair(f, .735 + m, .0018) + .8 * hair(f, .80 + m, .0025);
  return pal(f) + l * tip * float3(.75, .62, .85);
}

#elif SCENE == 5 // Current
float3 scene(float2 p) {
  float2 q = ax(p, 28.); float n = N(0, p), a = q.x, b = q.y + .05 * n, v = 0.;
  for (int k = 0; k < 21; k++) {
    float4 e = R[k * 2], g = R[k * 2 + 1]; float K = float(k);
    float body = clamp((e.y + .16 * sin(T * .45 + K * 1.7) - a) / e.z, 0., 1.);
    if (body <= 0.) continue;
    float d = g.z * (b - e.x - .03 * sin(T * .31 + K * 2.3) - g.y * a - .05 * a * a * sin(K));
    float soft = .010 + .035 * body * (.5 + .5 * sin(1.3 * a + K + T * .4));
    if (d < -soft) continue;
    float U = max(d, 0.) / (e.w * (.12 + .88 * pow(body, .7)));
    float env = ss(0., .25, body) * (1. - .6 * ss(.6, 1., body)) * (k % 3 == 0 ? 1. + .55 * gs(body - .42 - .2 * sin(T * .5 + K), .16) : 1.);
    float arc = 1. + (.13 + .10 * sin(K)) * sin((a + 2.6 * d - 1.4 * d * d) * 21. + 3. * n + K * 2.1 - T * 1.1) * ss(.15, 1., U);
    v += g.x * ss(-soft, soft * .6, d) * (.62 * exp(-U * 1.3) + .55 * exp(-U * 9.)) * env * arc;
  }
  float haze = .5 + .5 * sin(2.6 * p.x - 1.1 * p.y + 1.8 * n - T * .3);
  v = v * (.45 + .75 * haze) + .10 * haze;
  v *= 1. - .6 * ss(.8, 2.2, p.x + .35 * p.y);
  for (int k = 0; k < 9; k++) {
    float4 h = R[42 + k]; float2 z = (float2(a, b) - h.xy) / h.zw; float e = length(z), end = ss(.75, 1., z.x);
    v += gs((e - 1.) * (.16 * end + h.w * (1. - end) + .03), .0028) * (.05 + .22 * end);
  }
  return pal(1.04 * (1. - exp(-1.45 * v)));
}

#elif SCENE == 6 // Molten
float3 scene(float2 p) {
  float2 z = ax(p, 50.); float a = z.x, b = z.y, n = N(0, p), P = .66;
  float wave = .085 * sin(6.3 * a + .9 * b + .35 * n - T * .5), q = (b + wave) / P + .12, i = floor(q), m = q - i - .5;
  float s = m * 2. / .74, e = abs(s), line_ = m - wave / P * 1.55;
  float off = .13 * sin(i * 2.4 + .6 + T * .25) + .13 * n + .13 * sin(1.5 * a + i * 1.9 + T * .35);
  float bend = pow(min(e, 1.), 14.) * sign(s); float3 o;
  for (int c = 0; c < 3; c++) { float d = c == 0 ? -.010 : c == 1 ? 0. : .012; o[c] = pal(.5 - .92 * line_ + off + d + bend * (.42 + d * 6.))[c]; }
  float aa = max(.015, px * 6.);
  o *= 1. - ss(1. - aa, 1., e);
  o += clamp(gs(e - .975, .016) * (s < 0. ? .35 + .3 * n : .75 + .25 * n), 0., 1.) * float3(.80, .86, .95);
  return o + gs(e - 1.075, .0045) * clamp(.10 + .22 * N(1, p), 0., 1.);
}

#elif SCENE == 7 // Petal
float3 scene(float2 p) {
  float2 q = ax(p, -28.); float a = q.x, b = q.y; float3 c = pal(.10 + .10 * ss(-1., 1., a));
  for (int i = 0; i < 8; i++) {
    float4 r = R[i]; float K = float(i);
    float x = r.z * a + r.w + T * (.14 + .02 * K), edge = r.x + r.y * sin(x) + .06 * N(0, p + K * 2.);
    float slope = r.y * r.z * cos(x), d = (b - edge) / sqrt(1. + slope * slope), w = max(px * 1.2, .002);
    c *= 1. - .62 * exp(min(d, 0.) * 6.5) * step(d, w);
    float glow = .55 + .45 * sin(1.4 * a + K * 1.3 + T * .4), D = max(d, 0.);
    float v = .13 + .035 * K * .6 + .56 * glow * exp(-D * 3.4) + .20 * exp(-D * 1.1) + .34 * glow * exp(-D * 42.) - .10 * slope;
    v += .035 * sin(9. * D + 3. * N(1, p * .6 + K));
    c = lerp(c, pal(v), ss(-w, w, d));
  }
  return c;
}

#elif SCENE == 8 // Flute
float beam(float p) { float f = frac(p / TAU); return ss(0., .62, f) * (1. - ss(.66, .92, f)); }
float3 scene(float2 p) {
  float2 q = ax(p, -33.); float a = q.x, b = q.y + .035 * a * a + .012 * sin(2. * a), P = .385;
  float z = b / P + .22, i = floor(z), s = z - i; int k = clamp(int(i) + 32, 0, 63);
  float2 g = (p + M * .12 - float2(-.60 + .2 * sin(T * .21), .02 + .10 * p.x)) / float2(1.55, .74);
  float env = ss(.42, 1.75, length(g)) * .95 + .22 * ss(.25, 1., -p.y);
  float fall = a + .65 * s * P;
  float b1 = beam(4.1 * (fall + .16 * s * s) + 2. * i + 1.9 - T * .45), b2 = beam(-8.5 * (fall - .22 * s) + R[k / 4][k % 4] - T * .6);
  float m = sin(1.1 * i + .8 * a), v = env * (.10 + .92 * b1 * (.55 + .45 * m * m) + .34 * b2);
  v *= (.50 + .62 * pow(s, 1.2)) * (1. - .55 * gs(s - .04, .10));
  v += (gs(s, .020) * .55 + gs(1. - s, .050)) * (.10 + .62 * ss(.05, 1., env * (.55 + .5 * N(0, p)) + .10));
  return pal(v);
}

#elif SCENE == 9 // Rush
float3 scene(float2 p) {
  float2 q = ax(p, -23.); float a = q.x, b = q.y + .035 * a * abs(a) + .03 * N(0, p * .7), off = 0.;
  for (int i = 0; i < 5; i++) { float4 k = R[i]; off += k.z * sin(k.x * b + k.y + .4 * sin(k.x * .37 * b) + T * (.35 + .12 * float(i))); }
  float fan = ss(-1.05, -.2, b), sa = a + off * (.25 + .95 * fan);
  sa += .085 * sin(170. * b + 7. * sin(4. * b)) * gs(b - .12 - .25 * a, .30) * fan;
  float v = 0.;
  for (int i = 0; i < 15; i++) {
    float4 e = R[5 + i * 2]; float g = R[6 + i * 2].x, y = (b - e.y) / e.w;
    v += g * exp(-pow(abs(sa - e.x - .16 * sin(T * .6 + float(i) * 1.9)) / e.z, 2.6) - y * y);
  }
  float st = .5 + .5 * sin(13. * b + 2.2 * sin(5.3 * b + 1.) + T * .2);
  v += .30 * fan * (1. - ss(-1.3, .75, sa - .9 * b)) * pow(st, 1.5) + .16 * fan * ss(.7, 1.9, sa) * st;
  return pal(v * .92);
}

#elif SCENE == 10 // Veil
float3 scene(float2 p) {
  float2 q = ax(p, -16.); float3 c = pal(.05 + .05 * N(0, p));
  for (int i = 0; i < 4; i++) {
    float4 r = R[i]; float K = float(i), x = q.x + .10 * N(1, q * .5 + K);
    float f = r.z * x + r.w + T * .22, fold = x + .34 * sin(f) + .10 * sin(2.7 * f + T * .3);
    float hem = r.x + r.y * sin(f + .8) + .05 * sin(3.1 * f), d = hem - q.y, D = max(d, 0.);
    float dens = 1. / (.35 + abs(1. + .34 * r.z * cos(f) + .27 * r.z * cos(2.7 * f + T * .3)));
    float ray = .62 + .22 * sin(fold * 41. + K) + .16 * sin(fold * 97. + 2. * K + T);
    float I = ss(-.01, .05, d) * exp(-D * (1.5 + .5 * sin(fold * 9.))) * ray * dens * (.62 - .07 * K);
    I *= .55 + .45 * sin(x * 1.7 + K * 2. - T * .3);
    float3 tone = pal(clamp(.80 - D * .52, .2, .8));
    c += tone * I * .95 + float3(.75, 1., .85) * gs(d - .02, .022) * I * .55;
  }
  return 1. - exp(-c * 1.25);
}

#elif SCENE == 11 // Prism
float2 rings(float a, float b) {
  float2 p = ax(float2(a, b), 45.) + .05 * float2(sin(T * .4), cos(T * .33)); float n = N(0, p), br = .04 * sin(T * .5);
  float r1 = length((p - float2(-.12, .02)) / float2(1.22, .98)) + .11 * n + br, r2 = length((p - float2(.10, .05)) / float2(.72, .60)) - .08 * n - br;
  float r3 = length(p - float2(2.35, 1.1)) + .05 * n;
  return float2(gs(r1 - 1., .085) + gs(r3 - .82, .09), gs(r2 - 1., .060));
}
float3 scene(float2 p) {
  float2 z = ax(p, -45.); float a = z.x, P = .60, q = z.y / P + .42, i = floor(q), s = (q - i) * 2. - 1., c = (i + .08) * P;
  float f = frac(q * 20.); f = min(f, 1. - f); float rib = 1. - ss(0., max(.045, px * 25.), f);
  float A = .80 * a + .14 * sin(i * 2.1 + .5 + T * .3) + .10 * s * s, B = .8 * c + .5 * P * (2.5 * s + .5 * s * s * s * s * s) + rib * .16;
  float3 rgb = ((float3)(0.)), sum = ((float3)(0.));
  for (int k = 0; k < 9; k++) {
    float l = float(k) / 8.; float3 w = float3(gs(l - .08, .30) + .25 * gs(l - 1., .13), gs(l - .47, .24), gs(l - .86, .25));
    float2 r = rings(A, B + (l - .5) * (.19 + .20 * s * s));
    rgb += (r.x + r.y * float3(.30, .13, .80)) * w; sum += w;
  }
  rgb /= sum; float3 o = pow(max(rgb, 0.), float3(1.9, 1.75, 1.05)); o.b += .02 * rgb.b;
  float e = 1. - abs(s), seam = gs(e - .035, .028) * clamp(gs(sin(1.05 * a + 1.9 * i + .6 - T * .5), .30) - .02, 0., 1.);
  o = o * (1. - .75 * gs(e, .05)) + seam * float3(.55, .66, .95);
  return o + rib * (.012 + .05 * clamp(N(0, p + float2(3., 0.)), 0., 1.)) * float3(.35, .5, 1.);
}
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
