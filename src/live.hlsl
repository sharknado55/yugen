// What happens to each picture of a moving wallpaper: it is laid on the screens, shrunk for frost, and blurred for hazy glass.

cbuffer Numbers : register(b0) {
    float2 mid;     // the middle of the part of the source that is shown, from 0 to 1
    float2 across;  // and how far it goes from left to right,
    float2 down;    // and from top to bottom
    float2 size;    // one pixel of the target
    float2 step_;   // one pixel of the source
    float2 way;     // the direction of the blur, in pixels of the source
    float2 parts;   // how much red and blue count for the light of a film that comes as light and colours apart, or 0
    float2 span;    // where its light begins, and how far it has to be stretched
    float2 rich;    // how far its colours have to be stretched, and nothing
    float2 last;    // where the picture ends in the row of the decoder, which has a little padding below
};

Texture2D image : register(t0);
Texture2D colours : register(t1);
// The same two when they are one of the pictures in the row that the decoder keeps.
Texture2DArray image_row : register(t0);
Texture2DArray colours_row : register(t1);
SamplerState even : register(s0);

struct Corner { float4 place : SV_Position; float2 uv : TEXCOORD; };

Corner whole(uint id : SV_VertexID) {
    Corner c;
    float2 at = float2(id == 1 ? 2 : 0, id == 2 ? 2 : 0);
    c.place = float4(at.x * 2 - 1, 1 - at.y * 2, 0, 1);
    c.uv = at;
    return c;
}

float4 together(float light, float2 colour) {
    float y = (light - span.x) * span.y;
    float2 uv = (colour - 128.0 / 255.0) * rich.x;
    float r = y + 2 * (1 - parts.x) * uv.y, b = y + 2 * (1 - parts.y) * uv.x;
    return float4(saturate(float3(r, (y - parts.x * r - parts.y * b) / (1 - parts.x - parts.y), b)), 1);
}

float4 lay(Corner c) : SV_Target {
    float2 at = mid + across * (c.uv.x - 0.5) + down * (c.uv.y - 0.5);
    float3 one = image.SampleLevel(even, at, 0).rgb;
    if (parts.x <= 0) return float4(one, 1);
    return together(one.r, colours.SampleLevel(even, at, 0).rg);
}

float4 lay_row(Corner c) : SV_Target {
    float2 at = mid + across * (c.uv.x - 0.5) + down * (c.uv.y - 0.5);
    return together(image_row.SampleLevel(even, float3(min(at, last - size / 2), 0), 0).r, colours_row.SampleLevel(even, float3(min(at, last - size), 0), 0).rg);
}

// The mean of the pixels that fall into this one. Its alpha says how far they are from it, which is how busy the picture is there.
float4 small(Corner c) : SV_Target {
    float2 cell = size;
    float4 sum = 0;
    float lights[25];
    int n = 0;
    [unroll] for (int y = 0; y < 5; y++) [unroll] for (int x = 0; x < 5; x++) {
        float3 p = image.SampleLevel(even, c.uv + (float2(x, y) - 2) * 0.2 * cell, 0).rgb;
        lights[n] = dot(p, float3(0.299, 0.587, 0.114));
        sum.rgb += p;
        n++;
    }
    sum.rgb /= 25;
    float middle = dot(sum.rgb, float3(0.299, 0.587, 0.114));
    [unroll] for (int i = 0; i < 25; i++) sum.a += abs(lights[i] - middle);
    return float4(sum.rgb, sum.a / 25);
}

float4 soft(Corner c) : SV_Target {
    float3 sum = 0;
    float all = 0;
    [unroll] for (int i = -6; i <= 6; i++) {
        float w = exp(-i * i / 12.0);
        sum += image.SampleLevel(even, c.uv + way * step_ * i, 0).rgb * w;
        all += w;
    }
    return float4(sum / all, 1);
}

// The water that the wallpapers of Afterglow are bent by: each point holds how far the picture is pushed there. It spreads, calms
// down, and the pointer drags it along. From passes.js of Afterglow.
cbuffer Push : register(b0) {
    float2 cell;
    float2 from;
    float2 to;
    float2 push;
    float wide;
    float keep;
    float far_;
    float nothing;
};

float4 stir(Corner c) : SV_Target {
    float2 d = image.SampleLevel(even, c.uv, 0).xy, q = c.uv - float2(d.x / wide, d.y) * 0.06;
    float2 m = image.SampleLevel(even, q, 0).xy * 0.5 + (image.SampleLevel(even, q + float2(cell.x, 0), 0).xy + image.SampleLevel(even, q - float2(cell.x, 0), 0).xy
        + image.SampleLevel(even, q + float2(0, cell.y), 0).xy + image.SampleLevel(even, q - float2(0, cell.y), 0).xy) * 0.125;
    float2 p = float2((c.uv.x * 2 - 1) * wide, c.uv.y * 2 - 1), ab = to - from;
    float t = saturate(dot(p - from, ab) / max(dot(ab, ab), 1e-6)), r = length(p - from - ab * t) / far_;
    m = m * keep + push * exp(-r * r);
    float l = length(m);
    if (l > 0.34) m *= 0.34 / l;
    return float4(m, 0, 1);
}
