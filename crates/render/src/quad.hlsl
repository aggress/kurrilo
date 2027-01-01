// One instanced quad per background, glyph, decoration or cursor; coordinates in pixels.
// `first`: the draw's first quad, as an instance's ID starts at 0 whatever the draw's start.
cbuffer Viewport : register(b0) { float2 size; uint first; };

struct Quad {
    float4 rect;  // x, y, width, height
    float2 uv;    // the glyph's top-left in the atlas
    float solid;  // 1: fill with `color`; 0: copy the atlas; 2: an image, `color` its source rect from 0 to 1
    float pad;
    float4 color; // premultiplied
};
StructuredBuffer<Quad> quads : register(t0);
Texture2D<float4> atlas : register(t1);
Texture2D<float4> image : register(t2);
SamplerState linear_clamp : register(s0);

struct V {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    nointerpolation float4 color : COLOR;
    nointerpolation float solid : SOLID;
    nointerpolation float2 alpha : ALPHA;
};

V vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    Quad q = quads[first + instance];
    float2 corner = float2(vertex & 1, vertex >> 1);
    V o;
    o.pos = float4((q.rect.xy + corner * q.rect.zw) / size * float2(2, -2) + float2(-1, 1), 0, 1);
    bool is_image = q.solid > 1.5 && q.solid < 3.5;
    o.uv = is_image ? lerp(q.color.xy, q.color.zw, corner) : q.uv + corner * q.rect.zw;
    o.color = q.color;
    o.solid = q.solid;
    o.alpha = q.uv;
    return o;
}

float4 ps(V i) : SV_Target {
    if (i.solid > 2.5 && i.solid < 3.5) {
        float4 c = image.Sample(linear_clamp, i.uv);
        float a = c.a * i.alpha.x;
        return float4(c.rgb * a * i.alpha.y, a);
    }
    if (i.solid > 1.5 && i.solid < 2.5) {
        float4 c = image.Sample(linear_clamp, i.uv);
        return float4(c.rgb * c.a, c.a);
    }
    return i.solid > 0 ? i.color : atlas.Load(int3(i.uv, 0));
}
