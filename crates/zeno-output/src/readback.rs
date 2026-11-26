//! Asynchronous GPU → CPU readback of the program render target.
//!
//! A small ring of staging buffers lets the compositor keep rendering while earlier frames
//! are mapped, so the encoder feed never stalls the UI thread with `device.poll(Wait)`.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const RING: usize = 3;

const SLOT_FREE: u8 = 0;
const SLOT_PENDING: u8 = 1;
const SLOT_READY: u8 = 2;
const SLOT_FAILED: u8 = 3;

struct Slot {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    sequence: u64,
}

/// Copies a texture into tightly packed RGBA8 frames without blocking.
pub struct FrameReadback {
    width: u32,
    height: u32,
    padded_row: u32,
    slots: Vec<Slot>,
    next_sequence: u64,
    last_delivered: u64,
}

impl FrameReadback {
    /// Creates a readback ring for `width`×`height` RGBA8 textures.
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row = unpadded.div_ceil(align) * align;
        let slots = (0..RING)
            .map(|i| Slot {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("ProgramReadback{i}")),
                    size: (padded_row * height) as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(SLOT_FREE)),
                sequence: 0,
            })
            .collect();
        Self {
            width,
            height,
            padded_row,
            slots,
            next_sequence: 1,
            last_delivered: 0,
        }
    }

    /// Dimensions this ring was created for.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Schedules a copy of `texture` (which must match the ring size and be `COPY_SRC`).
    /// Returns `false` when every slot is still in flight; the frame is then skipped.
    pub fn capture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> bool {
        let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.state.load(Ordering::Acquire) == SLOT_FREE)
        else {
            return false;
        };

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ProgramReadbackCopy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        slot.sequence = self.next_sequence;
        self.next_sequence += 1;
        slot.state.store(SLOT_PENDING, Ordering::Release);
        let state = slot.state.clone();
        slot.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                state.store(
                    if result.is_ok() {
                        SLOT_READY
                    } else {
                        SLOT_FAILED
                    },
                    Ordering::Release,
                );
            });
        true
    }

    /// Copies `texture` and waits for the result (for one-off grabs such as screenshots).
    pub fn capture_blocking(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Option<Vec<u8>> {
        let size = texture.size();
        let mut rb = Self::new(device, size.width, size.height);
        if !rb.capture(device, queue, texture) {
            return None;
        }
        for _ in 0..200 {
            let _ = device.poll(wgpu::Maintain::Wait);
            if let Some(frame) = rb.poll(device) {
                return Some(Arc::try_unwrap(frame).unwrap_or_else(|a| (*a).clone()));
            }
        }
        None
    }

    /// Drives pending maps and returns the newest completed frame, if any.
    pub fn poll(&mut self, device: &wgpu::Device) -> Option<Arc<Vec<u8>>> {
        let _ = device.poll(wgpu::Maintain::Poll);

        let mut newest: Option<(u64, Vec<u8>)> = None;
        for slot in &mut self.slots {
            match slot.state.load(Ordering::Acquire) {
                SLOT_READY => {
                    if slot.sequence > self.last_delivered
                        && newest.as_ref().is_none_or(|(seq, _)| slot.sequence > *seq)
                    {
                        let data = slot.buffer.slice(..).get_mapped_range();
                        let row = (self.width * 4) as usize;
                        let mut packed = Vec::with_capacity(row * self.height as usize);
                        for chunk in data.chunks(self.padded_row as usize) {
                            packed.extend_from_slice(&chunk[..row]);
                        }
                        drop(data);
                        newest = Some((slot.sequence, packed));
                    }
                    slot.buffer.unmap();
                    slot.state.store(SLOT_FREE, Ordering::Release);
                }
                SLOT_FAILED => slot.state.store(SLOT_FREE, Ordering::Release),
                _ => {}
            }
        }
        newest.map(|(seq, data)| {
            self.last_delivered = seq;
            Arc::new(data)
        })
    }
}
