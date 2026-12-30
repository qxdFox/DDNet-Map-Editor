struct Draw {
    // World rectangle shown on the whole window: x, y, width, height
    view: vec4f,
    color: vec4f,
    // Tiles only: first tile of this part of the layer and its size
    origin: vec2f,
    size: vec2f,
    // Tiles only: what is drawn of them, see below
    part: u32,
    // Tiles only: where this part starts in the layer
    first: vec2f,
    // Checkerboard only: the other squares
    second_color: vec4f,
    // Tiles only: the size of the layer. Outside, it goes on with the tiles at its edge.
    limit: vec2f,
}

@group(0) @binding(0) var<uniform> draw: Draw;
@group(0) @binding(1) var clamped: sampler;
@group(0) @binding(2) var repeated: sampler;
@group(0) @binding(3) var<storage, read> slots: array<vec4f>;

fn to_clip(world: vec2f) -> vec4f {
    let p = (world - draw.view.xy) / draw.view.zw;
    return vec4f(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
}

fn tint(texel: vec4f, color: vec4f) -> vec4f {
    // Textures are premultiplied, colors are not.
    return texel * vec4f(color.rgb * color.a, color.a);
}

// ---- Checkerboard behind the map: fills the window, `size` is the window in points.

const CHECKER_SQUARE = 16.0;

struct CheckerVertex {
    @builtin(position) position: vec4f,
    @location(0) point: vec2f,
}

@vertex
fn vs_checker(@builtin(vertex_index) i: u32) -> CheckerVertex {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    var out: CheckerVertex;
    out.point = corner * draw.size;
    out.position = vec4f(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    return out;
}

@fragment
fn fs_checker(in: CheckerVertex) -> @location(0) vec4f {
    let square = vec2u(floor(in.point / CHECKER_SQUARE));
    return select(draw.color, draw.second_color, ((square.x + square.y) & 1u) == 1u);
}

// ---- Tile layers: one rectangle, the fragment shader looks up which tile it is in.

// Speedups have their angle where others have flags, and 128 in the index from 180 degrees on.
const ARROW = 1u;
const SPEEDUP = 2u;
const TOP = 3u;
const BOTTOM = 4u;

// Which block of `cells` has the tiles of each 64x64 area, counted from 1. 0 is an empty area.
@group(1) @binding(0) var blocks: texture_2d<u32>;
// 16x16 blocks on each layer
@group(1) @binding(1) var cells: texture_2d_array<u32>;
@group(2) @binding(0) var tileset: texture_2d_array<f32>;

struct TileVertex {
    @builtin(position) position: vec4f,
    @location(0) tile: vec2f,
}

@vertex
fn vs_tiles(@builtin(vertex_index) i: u32) -> TileVertex {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    var out: TileVertex;
    out.tile = corner * draw.size;
    out.position = to_clip((draw.origin + out.tile) * 32.0);
    return out;
}

@fragment
fn fs_tiles(in: TileVertex) -> @location(0) vec4f {
    let dx = dpdx(in.tile);
    let dy = dpdy(in.tile);
    let at = clamp(floor(in.tile), vec2f(0.0), draw.size - 1.0);
    let tile = vec2u(clamp(at + draw.first, vec2f(0.0), draw.limit - 1.0));
    let block = textureLoad(blocks, tile / 64u, 0).r;
    if block == 0u {
        discard;
    }
    let n = block - 1u;
    let position = vec2u(n % 16u, n / 16u % 16u) * 64u + tile % 64u;
    let cell = textureLoad(cells, position, n / 256u, 0);
    var index = cell.r;
    var flags = cell.g;
    if index == 0u {
        discard;
    }
    if draw.part == ARROW {
        // One picture for each degree, and then turned by quarters
        index = cell.g % 90u;
        flags = select(0u, 3u, cell.r >= 128u) | select(0u, 8u, cell.g >= 90u);
    } else if draw.part == SPEEDUP {
        index = cell.r & 127u;
        flags = 0u;
    } else if draw.part >= TOP {
        index = select(cell.b, cell.a, draw.part == BOTTOM);
        flags = 0u;
        if index == 0u {
            discard;
        }
    }
    var uv = in.tile - at;
    if (flags & 8u) != 0u {
        uv = vec2f(uv.y, 1.0 - uv.x);
    }
    if (flags & 1u) != 0u {
        uv.x = 1.0 - uv.x;
    }
    if (flags & 2u) != 0u {
        uv.y = 1.0 - uv.y;
    }
    return tint(textureSampleGrad(tileset, clamped, uv, index, dx, dy), draw.color);
}

// ---- Quads: one instance each, moved by envelopes on the GPU.

@group(1) @binding(0) var quad_texture: texture_2d<f32>;

struct QuadInstance {
    @location(0) p01: vec4f,
    @location(1) p23: vec4f,
    @location(2) pivot: vec2f,
    @location(3) uv01: vec4f,
    @location(4) uv23: vec4f,
    @location(5) c0: vec4f,
    @location(6) c1: vec4f,
    @location(7) c2: vec4f,
    @location(8) c3: vec4f,
    // Indices into `slots` for position and color
    @location(9) slot: vec2u,
}

struct QuadVertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn vs_quads(@builtin(vertex_index) i: u32, q: QuadInstance) -> QuadVertex {
    var corners = array<u32, 6>(0u, 1u, 3u, 0u, 3u, 2u);
    var points = array<vec2f, 4>(q.p01.xy, q.p01.zw, q.p23.xy, q.p23.zw);
    var uvs = array<vec2f, 4>(q.uv01.xy, q.uv01.zw, q.uv23.xy, q.uv23.zw);
    var colors = array<vec4f, 4>(q.c0, q.c1, q.c2, q.c3);
    let corner = corners[i];
    let movement = slots[q.slot.x];
    let c = cos(movement.z);
    let s = sin(movement.z);
    let p = points[corner] - q.pivot;
    var out: QuadVertex;
    out.position = to_clip(q.pivot + vec2f(p.x * c - p.y * s, p.x * s + p.y * c) + movement.xy);
    out.uv = uvs[corner];
    out.color = colors[corner] * slots[q.slot.y] * draw.color;
    return out;
}

@fragment
fn fs_quads(in: QuadVertex) -> @location(0) vec4f {
    return tint(textureSample(quad_texture, repeated, in.uv), in.color);
}

// ---- Points of quads that can be dragged: green pivots and red corners. `size` and `origin`, the size of
// the window, are in pixels. The squares are on whole pixels, see `square_at` in quads.rs.

struct HandleVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) color: vec4f,
}

@vertex
fn vs_handles(@builtin(vertex_index) i: u32, q: QuadInstance) -> HandleVertex {
    var corners = array<u32, 6>(0u, 1u, 3u, 0u, 3u, 2u);
    var points = array<vec2f, 5>(q.pivot, q.p01.xy, q.p01.zw, q.p23.xy, q.p23.zw);
    let corner = corners[i % 6u];
    let at = (points[i / 6u] - draw.view.xy) / draw.view.zw * draw.origin;
    let start = floor(at - draw.size * 0.5 + 0.5);
    let p = (start + vec2f(f32(corner & 1u), f32(corner >> 1u)) * draw.size) / draw.origin;
    var out: HandleVertex;
    out.position = vec4f(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    out.color = select(vec4f(1.0, 0.0, 0.0, 1.0), vec4f(0.0, 1.0, 0.0, 1.0), i < 6u);
    return out;
}

@fragment
fn fs_handles(in: HandleVertex) -> @location(0) vec4f {
    return in.color;
}
