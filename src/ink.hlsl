// How one wallpaper becomes another one. Each style says how much of the new one is there, how both are bent, and what light or
// shade lies on them. Distances are in heights of a screen, from the place where somebody clicked.

cbuffer Numbers : register(b0) {
    float2 size;    // of the whole picture, in pixels
    float2 from;    // the click
    float2 offset;  // where the picture begins on the target
    float unit;     // the height of a screen in pixels
    float far;      // how far the farthest corner is
    float part;     // 0 is the old one, 1 the new one
    float style;
    float mode;     // 0 is all of it, 1 leaves out the new one, which is a film below, and 2 the old one,
                    // 3 is all of it for the soft picture of glass, whose alpha says how busy it is there
    float seed;
    float4 tone;    // the accent
};

Texture2D old_ : register(t0);
Texture2D new_ : register(t1);
Texture2D old_soft : register(t2);
Texture2D new_soft : register(t3);
SamplerState even : register(s0);

struct Corner { float4 place : SV_Position; float2 uv : TEXCOORD; };

// Anything from 0 to 1 for a pair of whole numbers. Counted in whole numbers too, so two cells that share a corner agree on it to
// the last bit. Otherwise a line is seen between them.
float chance(int2 p) {
    uint2 k = (uint2)p * uint2(1597334677u, 3812015801u);
    uint n = (k.x ^ k.y) * 1597334677u;
    n ^= n >> 15;
    return (n * 2246822519u >> 8) / 16777215.0;
}

float noise(float2 p) {
    int2 i = (int2)floor(p), j = i + 1;
    float2 f = frac(p);
    f = f * f * f * (f * (f * 6 - 15) + 10);
    return lerp(lerp(chance(i), chance(int2(j.x, i.y)), f.x), lerp(chance(int2(i.x, j.y)), chance(j), f.x), f.y);
}

float clouds(float2 p, int n) {
    float sum = 0, by = 0.5;
    for (int i = 0; i < n; i++) { sum += noise(p) * by; p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + 7.3; by *= 0.5; }
    return sum;
}

float slow(float t) { return 1 - pow(1 - saturate(t), 1.4); }
// The thinnest line that a small picture can show without steps.
float thin(float w) { return max(w, 1.6 / unit); }

struct Mix {
    float much;     // of the new one
    float2 bend_old, bend_new;
    float3 dims, adds;
    float fog;      // how much of the soft pictures
};

Mix ink(float2 q, float d, float2 way) {
    Mix r = (Mix)0;
    float2 s = q + seed * 13;
    float2 warp = float2(clouds(s * 1.7, 4), clouds(s * 1.7 + 31, 4)) - 0.47;
    float body = clouds(s * 1.5 + warp * 2.6, 5) - 0.47;
    // Thin arms run ahead of it, as in wet paper.
    float arms = 1 - abs(noise(way * 4.5 + seed * 5 + warp * 2.2) * 2 - 1);
    float grown = saturate(part * 5);
    float front = (far + 0.75) * slow(part) - 0.06;
    float e = front - d + grown * (body * 0.95 * saturate(d * 4) + (arms - 0.5) * 0.30 * saturate(d * 5) + (clouds(s * 9, 3) - 0.44) * 0.10) + 0.25 * exp(-d * d * 30) * grown;
    r.much = smoothstep(0, 0.10, e);
    float rim = exp(-pow((e - 0.05) / 0.06, 2)), wash = saturate(1 - e / 0.55) * r.much;
    float wet = smoothstep(-0.16, 0, e) * (1 - r.much);
    float fades = 1 - smoothstep(0.8, 1, part);
    r.dims = 1 - fades * saturate(rim * 0.62 + wash * (0.30 + body * 0.5) + wet * 0.34) * (1 - tone.rgb * 0.35);
    r.bend_new = warp * 0.10 * saturate(1 - e / 0.7) * fades;
    r.bend_old = -warp * 0.03 * wet;
    return r;
}

Mix ripple(float2 q, float d, float2 way) {
    Mix r = (Mix)0;
    float front = (far + 0.45) * (0.35 * part + 0.65 * slow(part));
    float s = d - front, calm = saturate(part * 7) * pow(1 - part, 0.6);
    float held = s > 0 ? exp(-s * s * 70) : exp(s * 2.6);
    float wave = sin(s * 27) * held * calm, slope = cos(s * 27) * held * calm;
    r.much = smoothstep(thin(0.007), -thin(0.007), s);
    r.bend_old = r.bend_new = way * (wave * 0.045 + slope * 0.02);
    float lit = dot(way, normalize(float2(-0.5, -0.85))) * slope;
    float crest = exp(-abs(s) / 0.022) * calm;
    r.adds = (max(lit, 0) * 0.40 + pow(saturate(lit), 5) * 0.6 + crest * 0.34) * lerp(1, tone.rgb, 0.25);
    r.dims = 1 - max(-lit, 0) * 0.45;
    return r;
}

Mix brush(float2 uv) {
    Mix r = (Mix)0;
    const int N = 5;
    float wet = 0, light = 0;
    float y = uv.y + (uv.x - 0.5) * 0.05;
    for (int i = 0; i < N; i++) {
        float goes = saturate((part - i * 0.135) / 0.46);
        goes = goes * goes * (3 - 2 * goes);
        float x = (i & 1) ? 1 - uv.x : uv.x;
        float v = (y - (i + 0.5) / N) * N + (noise(float2(x * 2.2 + seed * 9, i * 7.1)) - 0.5) * 0.34;
        float hair = noise(float2(x * 2.6 + i * 9.7, v * 15 + seed * 40)) * 0.55 + noise(float2(x * 7 + seed, v * 46 + i * 13)) * 0.45;
        float along = lerp(-0.30, 1.5, goes) - x - (hair - 0.5) * 0.42 - v * v * 0.12;
        float wide = smoothstep(0.86, 0.66, abs(v) + (hair - 0.5) * 0.30);
        // The hairs leave gaps where the paint is thin, and they close behind.
        float dry = smoothstep(0.34, 0.5, hair + saturate(along * 2.4));
        float mine = smoothstep(0, thin(0.02), along) * wide * dry;
        float fresh = mine * saturate(1 - along / 0.75) * (1 - smoothstep(0.86, 1, goes));
        light = lerp(light, hair - 0.5, mine);
        wet = lerp(wet, fresh, mine);
        r.much = max(r.much, mine);
    }
    float ends = smoothstep(0.93, 1, part);
    r.much = max(r.much, ends);
    wet *= 1 - ends;
    r.dims = 1 - wet * (0.30 - light * 0.7);
    r.adds = wet * saturate(light) * 0.22;
    return r;
}

Mix fans(float2 q) {
    Mix r = (Mix)0;
    // Scales in rows, each row over the one above, as on old fabrics of the sea.
    const float R = 0.15;
    float2 at = q / R, middle = 0;
    float row = floor((at.y + 1) * 2);
    for (int i = 0; i < 5; i++) {
        float2 c = float2(0, (row - i) * 0.5);
        float odd = fmod(abs(row - i), 2);
        c.x = floor((at.x - odd + 1) / 2) * 2 + odd;
        if (length(at - c) < 1) { middle = c; break; }
    }
    float2 l = at - middle;
    float rad = length(l);
    float begins = length(middle * R) / far * 0.62, t = saturate((part - begins) / 0.38);
    float opens = 1 - pow(1 - t, 2.4);
    float front = opens * 1.12 - rad;
    r.much = smoothstep(0, thin(0.0075) / R, front);
    float g = sin(t * 3.14159) * (t > 0 && t < 1);
    float lines = 0;
    for (int k = 1; k <= 4; k++) lines = max(lines, smoothstep(0.035, 0.012, abs(rad - k * 0.25 + 0.01)));
    float edge = exp(-pow(front / 0.07, 2));
    r.adds = g * (lines * 0.20 * r.much + edge * 0.42) * lerp(1, tone.rgb, 0.45);
    r.dims = 1 - g * (smoothstep(0.55, 1, rad) * 0.34 + (1 - r.much) * 0.18);
    r.bend_new = l * (1 - opens) * 0.05;
    return r;
}

Mix ember(float2 q, float d) {
    Mix r = (Mix)0;
    float2 s = q + seed * 13;
    float rough = clouds(s * 3.1, 5) - 0.47 + (clouds(s * 11, 3) - 0.44) * 0.22;
    float e = (far + 0.5) * (0.5 * part + 0.5 * slow(part)) - 0.10 - d + rough * 0.75 * saturate(part * 6);
    r.much = smoothstep(0, thin(0.006), e);
    float out_ = 1 - smoothstep(0.88, 1, part);
    float char_ = smoothstep(-0.13, -0.015, e) * (1 - r.much);
    float flick = 0.7 + 0.6 * noise(s * 16 + part * float2(0, 40));
    float heat = (exp(-pow((e + 0.006) / thin(0.012), 2)) * 1.5 + exp(-abs(e) / 0.035) * 0.55) * flick;
    // Sparks that rise from the edge.
    float2 c = q * 17 + float2(sin(q.y * 9 + part * 20) * 0.5, part * 34);
    int2 cell = (int2)floor(c);
    float lucky = chance(cell + 371);
    float spark = (lucky > 0.86) * smoothstep(0.16, 0.02, length(frac(c) - 0.5 - (float2(chance(cell + 911), chance(cell + 1433)) - 0.5) * 0.5)) * exp(-abs(e + 0.08) / 0.10);
    float3 fire = lerp(float3(1.0, 0.25, 0.04), float3(1.0, 0.80, 0.42), saturate(heat - 0.5));
    r.dims = 1 - char_ * 0.93 - r.much * exp(-e / 0.05) * 0.30 * out_;
    r.adds = fire * (heat + spark * 1.6) * out_;
    return r;
}

Mix mist(float2 q, float d) {
    Mix r = (Mix)0;
    float2 drift = float2(part * 0.55, -part * 0.12);
    float2 s = q * 1.15 + seed * 13 - drift;
    float body = clouds(s + (clouds(s * 1.4 + part * 0.7, 4) - 0.47) * 1.5, 5);
    float e = part * 1.75 - 0.22 - d / far * 0.40 - saturate((body - 0.2) / 0.55) * 0.60;
    r.much = smoothstep(0.12, 0.42, e);
    float veil = smoothstep(-0.25, 0.20, e) * (1 - smoothstep(0.30, 0.85, e)) * sin(saturate(part) * 3.14159);
    r.fog = saturate(veil * 1.4);
    r.adds = veil * (0.10 + 0.16 * body) * lerp(1, tone.rgb, 0.3);
    r.dims = 1;
    r.bend_old = r.bend_new = (body - 0.47) * 0.05 * veil;
    return r;
}

float4 main(Corner c) : SV_Target {
    float2 at = c.place.xy - offset, uv = at / size, q = (at - from) / unit;
    float d = length(q);
    float2 way = q / max(d, 0.0001);
    Mix r;
    [branch] if (style < 0.5) r = ink(q, d, way);
    else if (style < 1.5) r = ripple(q, d, way);
    else if (style < 2.5) r = brush(uv);
    else if (style < 3.5) r = fans(q);
    else if (style < 4.5) r = ember(q, d);
    else r = mist(q, d);
    if (part <= 0) { r = (Mix)0; r.dims = 1; }
    if (part >= 1) { r = (Mix)0; r.dims = 1; r.much = 1; }
    // At the sides of the screen there is nothing to bend in from.
    float2 side = saturate(min(uv, 1 - uv) * size / unit * 14) * unit / size;
    float2 a = uv + r.bend_old * side, b = uv + r.bend_new * side;
    float4 first = old_.SampleLevel(even, a, 0), second = new_.SampleLevel(even, b, 0);
    float3 was = lerp(first.rgb, old_soft.SampleLevel(even, a, 0).rgb, r.fog);
    float3 is = lerp(second.rgb, new_soft.SampleLevel(even, b, 0).rgb, r.fog);
    float3 was_part = was * (1 - r.much) * r.dims, is_part = is * r.much * r.dims;
    float shade = dot(r.dims, 1.0 / 3);
    if (mode > 2.5) return float4(saturate(was_part + is_part + r.adds), lerp(first.a, second.a, r.much));
    // Where the film below is seen, this is only the shade and the light on it.
    if (mode > 1.5) return float4(saturate(is_part + r.adds), 1 - (1 - r.much) * shade);
    if (mode > 0.5) return float4(saturate(was_part + r.adds), 1 - r.much * shade);
    return float4(saturate(was_part + is_part + r.adds), 1);
}
