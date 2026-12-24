//! Measures tile sizes and pixel formats, to settle U-01, U-02 and U-05 in the roadmap.

use std::error::Error;
use std::fmt::{self, Write as _};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use egui::Ui;
use wgpu::{
    AddressMode, Backends, BindGroup, BindGroupDescriptor, BindGroupEntry, BindingResource,
    BlendState, BufferDescriptor, BufferUsages, Color, ColorTargetState, ColorWrites,
    CommandEncoder, Device, DeviceDescriptor, Extent3d, FilterMode, FragmentState, Instance,
    InstanceDescriptor, LoadOp, MapMode, Operations, Origin3d, PollType, PowerPreference, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    RequestAdapterOptions, SamplerDescriptor, ShaderModule, StoreOp, TexelCopyBufferInfo,
    TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension, VertexState,
};

use crate::window::block_on;

type Failure = Box<dyn Error + Send + Sync>;

const CANVAS: [u32; 2] = [2048, 1280];
const SCREEN: [u32; 2] = [1920, 1080];
/// Pixels in the source tiles, 16 or 32 MiB, so that they do not fit in GPU caches.
const SOURCE_PIXELS: u32 = 2048 * 2048;
const LAYERS: u32 = 20;
const BRUSH: u32 = 300;
/// Runs that are not counted, because the GPU is still raising its clock.
const WARM_UP: usize = 3;
const TIME_PER_ITEM: Duration = Duration::from_millis(500);

const BYTE: TextureFormat = TextureFormat::Rgba8Unorm;
const HALF: TextureFormat = TextureFormat::Rgba16Float;

pub enum Bench {
    Idle,
    Running(Receiver<Message>, String),
    Done(String),
}

pub enum Message {
    Progress(String),
    Done(String),
}

impl Bench {
    pub fn show(&mut self, ui: &mut Ui, backends: Backends) {
        self.receive();
        ui.label("GPU の速さを 1 分ほど測ります。その間はほかの操作を控えてください。");
        match self {
            Self::Running(_, progress) => {
                ui.label(format!("計測中: {progress}"));
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            Self::Idle | Self::Done(_) => {
                if ui.button("計測を始める").clicked() {
                    *self = Self::start(backends);
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Self::Done(report) = self {
            if ui.button("結果をコピー").clicked() {
                ui.ctx().copy_text(report.clone());
            }
            egui::ScrollArea::both().show(ui, |ui| ui.monospace(report.as_str()));
        }
    }

    fn start(backends: Backends) -> Self {
        let (sender, receiver) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("gpu bench".to_owned())
            .spawn(move || {
                let progress = |text: String| {
                    // The window may already be closed.
                    let _ = sender.send(Message::Progress(text));
                };
                let report = run(backends, progress)
                    .unwrap_or_else(|error| format!("計測できませんでした。\n{error}"));
                let _ = sender.send(Message::Done(report));
            });
        match spawned {
            Ok(_) => Self::Running(receiver, "準備".to_owned()),
            Err(error) => Self::Done(format!("計測を始められませんでした。\n{error}")),
        }
    }

    fn receive(&mut self) {
        while let Self::Running(receiver, progress) = self {
            match receiver.try_recv() {
                Ok(Message::Progress(text)) => *progress = text,
                Ok(Message::Done(report)) => *self = Self::Done(report),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    *self = Self::Done("計測が途中で止まりました。".to_owned());
                }
            }
        }
    }
}

pub fn run(backends: Backends, progress: impl Fn(String)) -> Result<String, Failure> {
    let mut descriptor = InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = Instance::new(descriptor);
    let adapter = block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..RequestAdapterOptions::default()
    }))?;
    let info = adapter.get_info();
    let (device, queue) = block_on(adapter.request_device(&DeviceDescriptor::default()))?;
    let problem = Arc::new(Mutex::new(None));
    let shared = Arc::clone(&problem);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(|| error.to_string());
    }));
    let shader = device.create_shader_module(wgpu::include_wgsl!("gpu_bench.wgsl"));

    let mut report = format!(
        "NARu-paint {} GPU の計測 ({})\nGPU: {} / {:?} / {} {}\n単位 ms、中央値 / 95%\n",
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        info.name,
        info.backend,
        info.driver,
        info.driver_info,
    );
    for tile in [256, 128] {
        for (source, target) in [(BYTE, BYTE), (BYTE, HALF), (HALF, HALF)] {
            let title = format!(
                "[{tile} px、レイヤー {}、合成 {}]",
                bits(source),
                bits(target)
            );
            progress(title.clone());
            writeln!(report, "\n{title}")?;
            let measured = Case::new(&device, &queue, &shader, tile, source, target)
                .and_then(|case| case.measure(&mut report));
            // A GPU error is the cause of whatever failed after it.
            if let Some(error) = problem
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            {
                return Err(error.into());
            }
            measured?;
        }
    }
    Ok(report)
}

fn bits(format: TextureFormat) -> &'static str {
    if format == HALF { "16F" } else { "8bit" }
}

struct Case<'a> {
    device: &'a Device,
    queue: &'a Queue,
    tile: u32,
    source_format: TextureFormat,
    target_format: TextureFormat,
    pixels: Vec<Vec<u8>>,
    source: Texture,
    composite: (RenderPipeline, BindGroup),
    target: Texture,
    target_views: Vec<TextureView>,
    within_tile: (RenderPipeline, BindGroup),
    with_neighbors: (RenderPipeline, BindGroup),
    screen: TextureView,
}

impl<'a> Case<'a> {
    fn new(
        device: &'a Device,
        queue: &'a Queue,
        shader: &ShaderModule,
        tile: u32,
        source_format: TextureFormat,
        target_format: TextureFormat,
    ) -> Result<Self, Failure> {
        let texture = |[width, height]: [u32; 2], layers, format, usage| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let pipeline = |entry, format, blend| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: VertexState {
                    module: shader,
                    entry_point: Some("cover"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module: shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend,
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..SamplerDescriptor::default()
        });
        let array = |texture: &Texture| {
            texture.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..TextureViewDescriptor::default()
            })
        };
        let slots = SOURCE_PIXELS / (tile * tile);
        let source = texture(
            [tile, tile],
            slots,
            source_format,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::COPY_SRC,
        );
        let count = CANVAS[0] / tile * (CANVAS[1] / tile);
        let target = texture(
            [tile, tile],
            count,
            target_format,
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
        );
        let target_views = (0..count)
            .map(|layer| {
                target.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..TextureViewDescriptor::default()
                })
            })
            .collect();
        let group = |pipeline: &RenderPipeline, texture: &Texture, sampled| {
            let view = array(texture);
            let mut entries = vec![BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&view),
            }];
            if sampled {
                entries.push(BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&sampler),
                });
            }
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let composite = pipeline(
            "composite",
            target_format,
            Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let within_tile = pipeline("show_within_tile", BYTE, None);
        let with_neighbors = pipeline("show_with_neighbors", BYTE, None);
        let case = Self {
            device,
            queue,
            tile,
            source_format,
            target_format,
            pixels: (0..slots)
                .map(|slot| tile_pixels(slot, tile, source_format))
                .collect(),
            composite: (composite.clone(), group(&composite, &source, false)),
            within_tile: (within_tile.clone(), group(&within_tile, &target, true)),
            with_neighbors: (
                with_neighbors.clone(),
                group(&with_neighbors, &target, false),
            ),
            source,
            target,
            target_views,
            screen: texture(SCREEN, 1, BYTE, TextureUsages::RENDER_ATTACHMENT)
                .create_view(&TextureViewDescriptor::default()),
        };
        for slot in 0..slots {
            case.upload(slot);
        }
        case.check()?;
        Ok(case)
    }

    fn measure(&self, report: &mut String) -> Result<(), Failure> {
        let all = self.target_views.len() as u32;
        let brush = |turn: usize| {
            let start = Instant::now();
            let tiles = brush_tiles(turn, self.tile);
            for tile in &tiles {
                self.upload(tile * LAYERS % self.pixels.len() as u32);
            }
            self.submit(|encoder| self.compose(encoder, tiles.iter().copied(), 3))?;
            Ok(start.elapsed())
        };
        let touched: usize = (0..16).map(|turn| brush_tiles(turn, self.tile).len()).sum();
        writeln!(
            report,
            "筆の更新 (平均 {:.1} 枚)  {}",
            touched as f64 / 16.0,
            timed(brush)?
        )?;
        writeln!(
            report,
            "全面の合成 ({LAYERS} 層)  {}",
            timed(|_| self.submit(|encoder| self.compose(encoder, 0..all, LAYERS)))?
        )?;
        writeln!(
            report,
            "転送 (2048x2048)  {}",
            timed(|_| {
                let start = Instant::now();
                (0..self.pixels.len() as u32).for_each(|slot| self.upload(slot));
                self.submit(|_| ())?;
                Ok(start.elapsed())
            })?
        )?;
        writeln!(
            report,
            "表示  タイル内 {}、隣も読む {}",
            timed(|_| self.submit(|encoder| self.show(encoder, &self.within_tile)))?,
            timed(|_| self.submit(|encoder| self.show(encoder, &self.with_neighbors)))?
        )?;
        for tiles in [1, 16, 256] {
            let mut busy = Vec::new();
            let total = timed(|_| {
                let start = Instant::now();
                let (_, blocked) = self.read_back(tiles)?;
                busy.push(blocked);
                Ok(start.elapsed())
            })?;
            writeln!(
                report,
                "読み戻し {tiles} 枚  {total}、うち占有 {}",
                Times::of(busy.split_off(WARM_UP))
            )?;
        }
        Ok(())
    }

    fn upload(&self, slot: u32) {
        self.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.source,
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: slot,
                },
                aspect: TextureAspect::All,
            },
            &self.pixels[slot as usize],
            self.layout(self.source_format),
            self.extent(1),
        );
    }

    /// Returns the time from now until the GPU is done.
    fn submit(&self, record: impl FnOnce(&mut CommandEncoder)) -> Result<Duration, Failure> {
        let start = Instant::now();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        record(&mut encoder);
        self.queue.submit([encoder.finish()]);
        self.device.poll(PollType::wait_indefinitely())?;
        Ok(start.elapsed())
    }

    fn compose(&self, encoder: &mut CommandEncoder, tiles: impl Iterator<Item = u32>, layers: u32) {
        for tile in tiles {
            let first = tile * LAYERS;
            draw(
                encoder,
                &self.target_views[tile as usize],
                &self.composite,
                first..first + layers,
            );
        }
    }

    fn show(&self, encoder: &mut CommandEncoder, pipeline: &(RenderPipeline, BindGroup)) {
        draw(encoder, &self.screen, pipeline, 0..1);
    }

    /// Returns the pixels and how long the calling thread was busy rather than waiting.
    fn read_back(&self, tiles: u32) -> Result<(Vec<u8>, Duration), Failure> {
        let start = Instant::now();
        let layout = self.layout(self.target_format);
        let size = tile_bytes(self.tile, self.target_format);
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: size * u64::from(tiles),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for tile in 0..tiles {
            encoder.copy_texture_to_buffer(
                TexelCopyTextureInfo {
                    texture: &self.target,
                    mip_level: 0,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: tile % self.target_views.len() as u32,
                    },
                    aspect: TextureAspect::All,
                },
                TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: TexelCopyBufferLayout {
                        offset: size * u64::from(tile),
                        ..layout
                    },
                },
                self.extent(1),
            );
        }
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        buffer.map_async(MapMode::Read, .., move |result| {
            // The receiver is gone only when this function has already failed.
            let _ = sender.send(result);
        });
        let submitted = start.elapsed();
        self.device.poll(PollType::wait_indefinitely())?;
        receiver.recv()??;
        let copying = Instant::now();
        let bytes = buffer.get_mapped_range(..)?.to_vec();
        Ok((bytes, submitted + copying.elapsed()))
    }

    /// Compares one composited pixel with the same calculation on the CPU.
    fn check(&self) -> Result<(), Failure> {
        let (tile, x, y) = (3, 37, 90);
        self.submit(|encoder| self.compose(encoder, 0..=tile, LAYERS))?;
        let (bytes, _) = self.read_back(tile + 1)?;
        let mut expected = [0.0_f32; 4];
        for instance in tile * LAYERS..(tile + 1) * LAYERS {
            let color = noise(instance % self.pixels.len() as u32, x, y);
            let scale = if self.source_format == HALF {
                256.0
            } else {
                255.0
            };
            let color = color.map(|value| f32::from(value) / scale);
            for (below, above) in expected.iter_mut().zip(color) {
                *below = above + *below * (1.0 - color[3]);
            }
        }
        let start = tile_bytes(self.tile, self.target_format) * u64::from(tile)
            + u64::from(
                (y * self.tile + x) * self.target_format.block_copy_size(None).unwrap_or(0),
            );
        let bytes = &bytes[start as usize..];
        for (channel, expected) in expected.into_iter().enumerate() {
            let actual = if self.target_format == HALF {
                half_to_f32(u16::from_le_bytes([
                    bytes[channel * 2],
                    bytes[channel * 2 + 1],
                ]))
            } else {
                f32::from(bytes[channel]) / 255.0
            };
            // Rounding in each of the layers adds up.
            if (actual - expected).abs() > 0.02 {
                return Err(format!(
                    "合成の結果が合いません (成分 {channel}: {actual:.3}、正しくは {expected:.3})"
                )
                .into());
            }
        }
        Ok(())
    }

    fn layout(&self, format: TextureFormat) -> TexelCopyBufferLayout {
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((tile_bytes(self.tile, format) / u64::from(self.tile)) as u32),
            rows_per_image: Some(self.tile),
        }
    }

    fn extent(&self, layers: u32) -> Extent3d {
        Extent3d {
            width: self.tile,
            height: self.tile,
            depth_or_array_layers: layers,
        }
    }
}

fn draw(
    encoder: &mut CommandEncoder,
    view: &TextureView,
    (pipeline, group): &(RenderPipeline, BindGroup),
    instances: std::ops::Range<u32>,
) {
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, instances);
}

fn tile_bytes(tile: u32, format: TextureFormat) -> u64 {
    u64::from(tile) * u64::from(tile) * if format == HALF { 8 } else { 4 }
}

/// Tiles under a square around the brush, at positions spread over the canvas.
fn brush_tiles(turn: usize, tile: u32) -> Vec<u32> {
    let turn = turn as u32 % 16;
    let left = turn * 619 % (CANVAS[0] - BRUSH);
    let top = turn * 367 % (CANVAS[1] - BRUSH);
    let columns = CANVAS[0] / tile;
    (top / tile..=(top + BRUSH - 1) / tile)
        .flat_map(|y| (left / tile..=(left + BRUSH - 1) / tile).map(move |x| y * columns + x))
        .collect()
}

/// Noise with premultiplied alpha, because GPUs compress plain colors.
fn noise(slot: u32, x: u32, y: u32) -> [u8; 4] {
    let mut hash =
        slot.wrapping_mul(73_856_093) ^ x.wrapping_mul(19_349_663) ^ y.wrapping_mul(83_492_791);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0x5bd1_e995);
    let [a, r, g, b] = hash.to_le_bytes();
    let alpha = 16 + a / 4;
    [r, g, b, 255].map(|value| (u32::from(value) * u32::from(alpha) / 255) as u8)
}

fn tile_pixels(slot: u32, tile: u32, format: TextureFormat) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(tile_bytes(tile, format) as usize);
    for y in 0..tile {
        for x in 0..tile {
            for value in noise(slot, x, y) {
                if format == HALF {
                    bytes.extend(half_from_256ths(value).to_le_bytes());
                } else {
                    bytes.push(value);
                }
            }
        }
    }
    bytes
}

/// `value / 256` as a half float, which is exact.
fn half_from_256ths(value: u8) -> u16 {
    let Some(exponent) = value.checked_ilog2() else {
        return 0;
    };
    let mantissa = (u16::from(value) << (10 - exponent)) & 0x3ff;
    ((exponent as u16 + 15 - 8) << 10) | mantissa
}

/// Only for zero and normal values.
fn half_to_f32(half: u16) -> f32 {
    if half == 0 {
        return 0.0;
    }
    let mantissa = 1.0 + f32::from(half & 0x3ff) / 1024.0;
    mantissa * 2.0_f32.powi(i32::from(half >> 10) - 15)
}

struct Times {
    median: Duration,
    high: Duration,
}

impl Times {
    fn of(mut times: Vec<Duration>) -> Self {
        times.sort_unstable();
        let at = |percent: usize| {
            let index = (times.len() * percent / 100).min(times.len().saturating_sub(1));
            times.get(index).copied().unwrap_or_default()
        };
        Self {
            median: at(50),
            high: at(95),
        }
    }
}

impl fmt::Display for Times {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        write!(f, "{:.2} / {:.2}", ms(self.median), ms(self.high))
    }
}

fn timed(mut run: impl FnMut(usize) -> Result<Duration, Failure>) -> Result<Times, Failure> {
    for turn in 0..WARM_UP {
        run(turn)?;
    }
    let start = Instant::now();
    let mut times = Vec::new();
    while times.len() < 5 || start.elapsed() < TIME_PER_ITEM {
        times.push(run(times.len())?);
    }
    Ok(Times::of(times))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_are_exact() {
        for value in 0..=u8::MAX {
            assert_eq!(
                half_to_f32(half_from_256ths(value)),
                f32::from(value) / 256.0
            );
        }
    }

    #[test]
    fn a_brush_touches_every_tile_it_overlaps() {
        assert_eq!(brush_tiles(0, 256), [0, 1, 8, 9]);
        assert_eq!(brush_tiles(0, 128).len(), 9);
        let last = CANVAS[0] / 128 * (CANVAS[1] / 128);
        assert!((0..16).all(|turn| brush_tiles(turn, 128).iter().all(|tile| *tile < last)));
    }

    #[test]
    fn times_are_ordered() {
        let times = Times::of((1..=100).rev().map(Duration::from_millis).collect());
        assert_eq!(times.to_string(), "51.00 / 96.00");
    }
}
