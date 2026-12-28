// Glass, drawn one pane at a time.
//
// The distance, bending, colour splitting and highlight formulas come from Backdrop by Kyant
// (https://github.com/Kyant0/AndroidLiquidGlass), Copyright 2025 Kyant, Apache License 2.0, see assets/licences/backdrop-Apache-2.0.txt.
// Changed for Serenity: one radius for all corners, drawn in screen space, bending and highlight in one pass, and translated to HLSL.

cbuffer Pane : register(b0) {
    float2 at;      // the pane on the screen, in pixels
    float2 size;
    float2 shift;   // from a pixel of what is drawn to a pixel of the screen
    float2 origin;  // where the picture begins on the screen
    float2 screen;  // how large the picture is on the screen
    float corner;
    float rim;
    float amount;
    float thin;     // one dp
    float vivid;
    float split;
    float shine;
    float white;
    float dim;
    float frosted;
    float4 tint;
    float fade;
    float edge;     // how much of the bright line around it is left
    float melt;     // how far this pane and the other one reach for each other, 0 without another
    float corner2;
    float2 at2;     // the other pane
    float2 size2;
    float2 soft;    // of both: 0 is clear glass, 1 is frost
    float2 dark;
    float rim2;
    float amount2;
    float upper;    // 1: the other one only touches the side away from the edge of the screen
    float bright;   // 1: the neck between both keeps its light
    float2 washed;  // how much of the two pictures below is laid over it
    float2 side;    // the way to that edge
};

Texture2D image : register(t0);
Texture2D frost : register(t1);    // its alpha says how busy the picture is there
Texture2D washes[2] : register(t2); // colours that lie over the glass, below its light
SamplerState even : register(s0);

float4 corners(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3 : -1, id == 2 ? -3 : 1, 0, 1);
}

float3 look(float2 p, float s) {
    float2 q = (p - origin) / screen;
    if (s <= 0) return image.SampleLevel(even, q, 0).rgb;
    if (s >= 1) return frost.SampleLevel(even, q, 0).rgb;
    return lerp(image.SampleLevel(even, q, 0).rgb, frost.SampleLevel(even, q, 0).rgb, s);
}

float3 rich(float3 c, float s) {
    float grey = dot(c, float3(0.299, 0.587, 0.114));
    c = saturate(lerp(float3(grey, grey, grey), c, vivid)) * lerp(dim, 1, s);
    // The brightest parts are held back, so white words can be read on them too.
    float bright = dot(c, float3(0.299, 0.587, 0.114));
    if (bright > 0.46) c *= (0.46 + (bright - 0.46) * 0.14) / bright;
    return lerp(c, tint.rgb, tint.a);
}

// Words cannot be read on small details, so glass turns to frost where the picture has many of them.
float3 calm(float3 c, float2 p) {
    float4 f = frost.SampleLevel(even, (p - origin) / screen, 0);
    return lerp(c, lerp(f.rgb, tint.rgb, tint.a), 0.9 * smoothstep(0.035, 0.11, f.a));
}

float away(float2 c, float2 mid, float r) {
    float2 q = abs(c) - (mid - r);
    return length(max(q, 0)) - r + min(max(q.x, q.y), 0);
}

float2 outwards(float2 c, float2 mid, float r) {
    float2 q = abs(c) - (mid - r);
    float2 way = c >= 0 ? 1 : -1;
    if (q.x >= 0 || q.y >= 0) return way * normalize(max(q, 0) + 0.0001);
    float x = step(q.y, q.x);
    return way * float2(x, 1 - x);
}

float4 pane(float4 place : SV_Position) : SV_Target {
    float2 p = place.xy + shift;
    float2 mid = size * 0.5;
    float2 c = p - at - mid;
    float d = away(c, mid, corner);
    float mine = 1, r = rim, a = amount;
    float down = saturate((c.y + mid.y) / size.y);
    float2 mid2 = size2 * 0.5;
    float2 c2 = p - at2 - mid2;
    float melt_ = melt * lerp(1, saturate(0.7 - dot(c / mid, side)), upper);
    float lit = 1;
    // Two panes that come close flow into one.
    if (melt_ > 0) {
        float d2 = away(c2, mid2, corner2);
        mine = saturate(0.5 + 0.5 * (d2 - d) / melt_);
        d = lerp(d2, d, mine) - melt_ * mine * (1 - mine);
        // A thin neck is no lamp.
        lit = 1 - 3 * mine * (1 - mine) * (1 - bright);
        r = lerp(rim2, rim, mine);
        a = lerp(amount2, amount, mine);
        down = lerp(saturate((c2.y + mid2.y) / size2.y), down, mine);
    }
    float s = lerp(soft.y, soft.x, mine);
    float cover = saturate(0.5 - d);
    if (cover <= 0) discard;
    float inside = max(-d, 0);
    float3 o, light = 0;
    if (frosted > 1.5) {
        // No glass at all, only a dark pane with a fine edge.
        o = lerp(float3(0.075, 0.09, 0.115), tint.rgb, tint.a);
        o = lerp(o, 1, (0.02 + 0.10 * shine * edge * saturate(thin + 0.5 - inside)));
    } else if (frosted > 0.5) {
        o = rich(look(p, 1), 1);
        if (tint.a < 0.01) o = lerp(o, 1, lerp(white + 0.05, max(white - 0.04, 0), down));
        o = lerp(o, 1, min(edge * shine, 2) * lerp(0.34, 0.09, down) * saturate(thin + 0.5 - inside));
    } else {
        float3 fill = lerp(white * 1.5, white * 0.5, down);
        if (inside >= r) o = calm(rich(look(p, s), s), p);
        else {
            float t = 1 - inside / r;
            float2 side = outwards(c, mid, min(corner * 1.5, min(mid.x, mid.y)));
            if (melt_ > 0) side = normalize(lerp(outwards(c2, mid2, min(corner2 * 1.5, min(mid2.x, mid2.y))), side, mine) + 0.0001);
            float2 way = normalize(side + 0.35 * normalize(lerp(c2, c, mine) + 0.001));
            float2 by = -(1 - sqrt(max(1 - t * t, 0))) * a * way;
            float2 to = p + by;
            float2 apart = split * by * clamp(c.x * c.y / (mid.x * mid.y), -1, 1);
            float3 red = look(to + apart, s), orange = look(to + apart * 0.667, s), yellow = look(to + apart * 0.333, s), green = look(to, s);
            float3 cyan = look(to - apart * 0.333, s), blue = look(to - apart * 0.667, s), purple = look(to - apart, s);
            o = float3(
                (red.r + orange.r + yellow.r) / 3.5 + purple.r / 7,
                orange.g / 7 + (yellow.g + green.g + cyan.g) / 3.5,
                (cyan.b + blue.b + purple.b) / 3);
            float facing = abs(dot(side, float2(0.5, 0.866)));
            float line_ = 1 - smoothstep(thin * 0.6, thin * 1.6, inside);
            // Without its line, light gathers softly along the edge.
            float glow = (0.07 + 0.09 * (1 - edge)) * facing * t * t * t;
            o = lerp(calm(rich(o, s), p), rich(o, s), 0.6 * t * t);
            light = shine * lit * (edge * (0.10 + 0.55 * facing) * line_ + glow);
        }
        if (tint.a < 0.01) o = lerp(o, 1, fill);
    }
    float over = mine * (washed.x + washed.y - washed.x * washed.y);
    if (over > 0) {
        float2 q = saturate((p - at) / size);
        o = lerp(o, washes[1].SampleLevel(even, q, 0).rgb, washed.y * mine);
        o = lerp(o, washes[0].SampleLevel(even, q, 0).rgb, washed.x * mine);
    }
    float night = lerp(dark.y, dark.x, mine);
    o = lerp(o, float3(0.039, 0.055, 0.078), night) + light * (1 - night * (1 - saturate(over * 4)));
    cover *= fade;
    return float4(min(o, 1) * cover, cover);
}

// The words of a layer, as they were drawn before.
float4 words(float4 place : SV_Position) : SV_Target { return image.Load(int3(place.xy + shift, 0)); }
