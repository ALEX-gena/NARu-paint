struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) instance: u32,
}

@group(0) @binding(0) var tiles: texture_2d_array<f32>;
@group(0) @binding(1) var linear_sampler: sampler;

@vertex
fn cover(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> Vertex {
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u));
    return Vertex(vec4f(corner * 4.0 - 1.0, 0.0, 1.0), instance);
}

@fragment
fn composite(in: Vertex) -> @location(0) vec4f {
    return textureLoad(tiles, vec2i(in.position.xy), in.instance % textureNumLayers(tiles), 0);
}

const CANVAS = vec2f(2048.0, 1280.0);

// Slightly rotated and reduced, so that every pixel is interpolated.
fn canvas_position(pixel: vec2f) -> vec2f {
    let p = (pixel - vec2f(960.0, 540.0)) * 0.95;
    return vec2f(p.x * 0.9962 - p.y * 0.0872, p.x * 0.0872 + p.y * 0.9962) + CANVAS * 0.5;
}

fn tile_layer(tile: vec2i, size: i32) -> i32 {
    return tile.y * (i32(CANVAS.x) / size) + tile.x;
}

// Correct only when the tiles carry a border.
@fragment
fn show_within_tile(in: Vertex) -> @location(0) vec4f {
    let size = i32(textureDimensions(tiles).x);
    let p = clamp(canvas_position(in.position.xy), vec2f(0.0), CANVAS - 1.0);
    let tile = vec2i(p) / size;
    let uv = (p - vec2f(tile * size)) / f32(size);
    return textureSampleLevel(tiles, linear_sampler, uv, tile_layer(tile, size), 0.0);
}

fn canvas_pixel(position: vec2i, size: i32) -> vec4f {
    let p = clamp(position, vec2i(0), vec2i(CANVAS) - 1);
    let tile = p / size;
    return textureLoad(tiles, p - tile * size, tile_layer(tile, size), 0);
}

@fragment
fn show_with_neighbors(in: Vertex) -> @location(0) vec4f {
    let size = i32(textureDimensions(tiles).x);
    let p = canvas_position(in.position.xy) - 0.5;
    let base = vec2i(floor(p));
    let part = fract(p);
    let top = mix(canvas_pixel(base, size), canvas_pixel(base + vec2i(1, 0), size), part.x);
    let bottom = mix(canvas_pixel(base + vec2i(0, 1), size), canvas_pixel(base + vec2i(1, 1), size), part.x);
    return mix(top, bottom, part.y);
}
