#include <metal_stdlib>
using namespace metal;

struct Vertex { packed_float3 position; packed_float3 normal; };

struct Frame {
    float4x4 viewProjection;
    float4x4 previousViewProjection;
    float4 eye;
    float4 sky;
    float4 sun;
    float4 accent;
    float4 jitterAndSize;
};

struct Surface {
    float4x4 model;
    float4x4 previousModel;
    float4 flags;
    float4 colorAndRoughness;
    float4 emissionAndMetalness;
};

struct Varyings {
    float4 position [[position]];
    float4 current;
    float4 previous;
    float3 world;
    float3 normal;
};

vertex Varyings sceneVertex(
    uint index [[vertex_id]], const device Vertex *vertices [[buffer(0)]],
    constant Frame &frame [[buffer(1)]], constant Surface &surface [[buffer(2)]])
{
    Varyings result;
    const float4 local = float4(float3(vertices[index].position), 1.0);
    const float4 world = surface.model * local;
    result.world = world.xyz;
    result.normal = (surface.model * float4(float3(vertices[index].normal), 0.0)).xyz;
    result.current = frame.viewProjection * world;
    result.previous = frame.previousViewProjection * surface.previousModel * local;
    result.position = result.current;
    result.position.xy += frame.jitterAndSize.xy * float2(2.0, -2.0)
        / frame.jitterAndSize.zw * result.position.w;
    return result;
}

struct RenderTargets {
    half4 hdr [[color(0)]];
    half2 motion [[color(1)]];
};

fragment RenderTargets sceneFragment(Varyings point [[stage_in]],
    constant Frame &frame [[buffer(1)]], constant Surface &surface [[buffer(2)]])
{
    const float3 normal = normalize(point.normal);
    const float3 light = normalize(float3(0.4, 0.8, 0.45));
    const float3 view = normalize(frame.eye.xyz - point.world);
    const float diffuse = max(0.0, dot(normal, light));
    const float specular = pow(max(0.0, dot(normal, normalize(light + view))),
                               mix(100.0, 6.0, surface.colorAndRoughness.a));
    const float3 base = surface.colorAndRoughness.rgb;
    const float3 sunlight = frame.sun.rgb * frame.sun.a;
    float3 color = base * (0.23 + diffuse * sunlight)
        + specular * sunlight * mix(float3(0.07), base, surface.emissionAndMetalness.a)
        + surface.emissionAndMetalness.rgb;
    if (surface.flags.x > 0.0) {
        const float2 grid = point.world.xz / 2.0;
        const float2 dist = abs(fract(grid + 0.5) - 0.5);
        const float2 width = min(fwidth(grid), float2(0.25));
        const float2 lines = 1.0 - smoothstep(width, 2.0 * width + 0.001, dist);
        color += frame.accent.rgb * max(lines.x, lines.y) * 0.12
            * (1.0 - smoothstep(9.0, 45.0, distance(point.world, frame.eye.xyz)));
    }
    color = mix(color, frame.sky.rgb, smoothstep(12.0, 90.0, distance(point.world, frame.eye.xyz)));
    const float2 motion = (point.previous.xy / point.previous.w - point.current.xy / point.current.w)
        * float2(0.5, -0.5) * frame.jitterAndSize.zw;
    return {half4(half3(color), 1.0h), half2(motion)};
}

struct ScreenVertex { float4 position [[position]]; float2 uv; };

vertex ScreenVertex screenVertex(uint index [[vertex_id]]) {
    const float2 position = float2(index == 1 ? 3.0 : -1.0, index == 2 ? 3.0 : -1.0);
    return {float4(position, 0.0, 1.0), position * float2(0.5, -0.5) + 0.5};
}

fragment half4 presentFragment(ScreenVertex point [[stage_in]], texture2d<half> image [[texture(0)]]) {
    constexpr sampler linearSampler(coord::normalized, address::clamp_to_edge, filter::linear);
    float3 color = float3(image.sample(linearSampler, point.uv).rgb);
    const float2 texel = 1.0 / float2(image.get_width(), image.get_height());
    const float2 offsets[] = {float2(-5, 0), float2(5, 0), float2(0, -5), float2(0, 5)};
    for (uint i = 0; i < 4; i++) {
        color += max(float3(image.sample(linearSampler, point.uv + offsets[i] * texel).rgb) - 0.85, 0.0) * 0.14;
    }
    color = clamp((color * (2.51 * color + 0.03)) / (color * (2.43 * color + 0.59) + 0.14), 0.0, 1.0);
    return half4(half3(pow(color, float3(1.0 / 2.2))), 1.0h);
}
