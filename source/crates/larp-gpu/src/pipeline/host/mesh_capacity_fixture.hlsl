// Synthetic mesh data and colors for the ordered draw regression.
cbuffer Color : register(b0) { uint drawIndex; };
ByteAddressBuffer headers : register(t0);
RWByteAddressBuffer predicate : register(u0);

struct Vertex {
    float4 position : SV_Position;
    float4 color : TEXCOORD0;
};

#ifndef CAP
#define CAP 128
#endif

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void mesh(uint3 group : SV_GroupID, uint lane : SV_GroupIndex,
    out vertices Vertex vertices[CAP], out indices uint3 triangles[CAP])
{
    uint packed = headers.Load(4 * group.x);
    uint v = packed & 2047;
    uint p = (packed >> 12) & 2047;
    uint first = v - 3;
    SetMeshOutputCounts(CAP, CAP);
    if (lane < CAP) {
        float2 tile = float2((group.x / 2) % 16, group.x / 32);
        float2 corner = lane == first + 1 ? float2(2.9, 0) :
            (lane == first + 2 ? float2(0, 2.9) : float2(0, 0));
        vertices[lane].position = float4((4 * tile.x + corner.x) / 32 - 1,
            1 - (4 * tile.y + corner.y) / 8, 0.5, 1);
        vertices[lane].color = float4((group.x & 1) ? 0.6 : 0.1,
            (drawIndex & 1) ? 0.2 : 0.8, float(group.x % 7) / 7.0, 0.21);
        triangles[lane] = lane == p - 1 && first + 2 < CAP ? uint3(first,first+1,first+2) : uint3(0,0,0);
    }
}

[numthreads(128, 1, 1)]
[outputtopology("triangle")]
void probe(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint packed = headers.Load(4 * group.x);
    if (lane == 0 && (packed >> 31) == 0 && (packed & 2047) <= 32 && ((packed >> 12) & 2047) <= 32) {
        predicate.InterlockedAdd(0, 0xffffffff);
    }
}

float4 pixel(Vertex input) : SV_Target0 { return input.color; }
