use core::sync::atomic::{AtomicBool, Ordering};
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{SampleFormat, Stream, StreamConfig};
use ironrdp_error::bail;
use ironrdp_rdpsnd::client::RdpsndClientHandler;
use ironrdp_rdpsnd::pdu::{AudioFormat, PitchPdu, VolumePdu, WaveFormat};
use tracing::{debug, error, trace, warn};

use crate::error::{RdpsndNativeError, RdpsndNativeErrorKind, RdpsndNativeResult};

#[derive(Debug)]
pub struct RdpsndBackend {
    // Unfortunately, Stream is not `Send`, so we move it to a separate thread.
    stream_handle: Option<JoinHandle<()>>,
    stream_ended: Arc<AtomicBool>,
    tx: Option<Sender<Vec<u8>>>,
    format_no: Option<usize>,
}

impl Default for RdpsndBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RdpsndBackend {
    pub fn new() -> Self {
        Self {
            tx: None,
            format_no: None,
            stream_handle: None,
            stream_ended: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Drop for RdpsndBackend {
    fn drop(&mut self) {
        self.close();
    }
}

impl RdpsndClientHandler for RdpsndBackend {
    fn get_formats(&self) -> &[AudioFormat] {
        &[
            #[cfg(feature = "opus")]
            AudioFormat {
                format: WaveFormat::OPUS,
                n_channels: 2,
                n_samples_per_sec: 48000,
                n_avg_bytes_per_sec: 192000,
                n_block_align: 4,
                bits_per_sample: 16,
                data: None,
            },
            AudioFormat {
                format: WaveFormat::PCM,
                n_channels: 2,
                n_samples_per_sec: 44100,
                n_avg_bytes_per_sec: 176400,
                n_block_align: 4,
                bits_per_sample: 16,
                data: None,
            },
        ]
    }

    fn wave(&mut self, format_no: usize, _ts: u32, data: Cow<'_, [u8]>) {
        if Some(format_no) != self.format_no {
            debug!("New audio format");
            self.close();
        }

        if self.stream_handle.is_none() {
            let (tx, rx) = mpsc::channel();
            self.tx = Some(tx);

            self.format_no = Some(format_no);
            let Some(format) = self.get_formats().get(format_no) else {
                warn!(?format_no, "Invalid format_no");
                return;
            };
            let format = format.clone();
            self.stream_ended.store(false, Ordering::Relaxed);
            let stream_ended = Arc::clone(&self.stream_ended);
            self.stream_handle = Some(thread::spawn(move || {
                let stream = match DecodeStream::new(&format, rx) {
                    Ok(stream) => stream,
                    Err(e) => {
                        error!(error = %e.report());
                        return;
                    }
                };
                debug!("Stream thread parking loop");
                while !stream_ended.load(Ordering::Relaxed) {
                    thread::park();
                }
                debug!("Stream thread unparked");
                drop(stream);
            }));
        }

        if let Some(ref tx) = self.tx {
            if let Err(error) = tx.send(data.to_vec()) {
                error!(%error);
            }
        };
    }

    fn set_volume(&mut self, volume: VolumePdu) {
        debug!(?volume);
    }

    fn set_pitch(&mut self, pitch: PitchPdu) {
        debug!(?pitch);
    }

    fn close(&mut self) {
        self.tx = None;
        if let Some(stream) = self.stream_handle.take() {
            self.stream_ended.store(true, Ordering::Relaxed);
            stream.thread().unpark();
            if let Err(err) = stream.join() {
                error!(?err, "Failed to join a stream thread");
            }
        }
    }
}

#[doc(hidden)]
pub struct DecodeStream {
    _dec_thread: Option<JoinHandle<()>>,
    stream: Stream,
}

impl DecodeStream {
    pub fn new(
        rx_format: &AudioFormat,
        #[allow(unused_mut)] mut rx: Receiver<Vec<u8>>,
    ) -> RdpsndNativeResult<Self> {
        #[allow(unused_mut)]
        let mut dec_thread = None;
        match rx_format.format {
            #[cfg(feature = "opus")]
            WaveFormat::OPUS => {
                let chan = match rx_format.n_channels {
                    1 => opus2::Channels::Mono,
                    2 => opus2::Channels::Stereo,
                    _ => bail!(
                        "unsupported channel count for Opus",
                        RdpsndNativeErrorKind::UnsupportedFormat,
                    ),
                };
                let (dec_tx, dec_rx) = mpsc::channel();
                let mut dec = opus2::Decoder::new(rx_format.n_samples_per_sec, chan).map_err(|e| {
                    RdpsndNativeError::new("creating Opus decoder", RdpsndNativeErrorKind::OpusInit).with_source(e)
                })?;
                dec_thread = Some(thread::spawn(move || {
                    while let Ok(pkt) = rx.recv() {
                        let nb_samples = match dec.get_nb_samples(&pkt) {
                            Ok(nb_samples) => nb_samples,
                            Err(error) => {
                                error!(?error, "Failed to get the number of samples of an Opus packet");
                                continue;
                            }
                        };

                        #[expect(
                            clippy::as_conversions,
                            reason = "opus::Channels has no conversions to usize implemented"
                        )]
                        let mut pcm_i16 = vec![0i16; nb_samples * chan as usize];
                        if let Err(error) = dec.decode(&pkt, &mut pcm_i16, false) {
                            error!(?error, "Failed to decode an Opus packet");
                            continue;
                        }
                        // Vec<u8> is what the channel carries downstream. Reinterpreting
                        // Vec<i16> -> Vec<u8> via cast_slice is safe (smaller alignment).
                        // Allocating as Vec<i16> in the first place avoids the alignment
                        // hazard of `bytemuck::cast_slice_mut::<u8, i16>` panicking when
                        // the allocator hands back a u8 buffer that is not 2-byte aligned
                        // (which manifested as a hard crash in #1202 under the burst of
                        // malformed Opus packets generated by a server reboot).
                        let pcm = bytemuck::cast_slice(&pcm_i16).to_vec();

                        if dec_tx.send(pcm).is_err() {
                            error!("Failed to send the decoded Opus packet over the channel");
                            // If send has failed, it means that the receiver has been dropped.
                            // There is no point in continuing the loop in this case.
                            break;
                        }
                    }
                }));
                rx = dec_rx;
            }
            WaveFormat::PCM => {}
            _ => bail!(
                "matching server-requested wave format",
                RdpsndNativeErrorKind::UnsupportedFormat,
            ),
        }

        let sample_format = match rx_format.bits_per_sample {
            8 => SampleFormat::U8,
            16 => SampleFormat::I16,
            _ => bail!(
                "only PCM 8/16 bit formats supported",
                RdpsndNativeErrorKind::UnsupportedFormat,
            ),
        };

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| RdpsndNativeError::new("no default output device", RdpsndNativeErrorKind::AudioDevice))?;
        let _supported_configs_range = device.supported_output_configs().map_err(|e| {
            RdpsndNativeError::new("no supported output configs", RdpsndNativeErrorKind::AudioDevice).with_source(e)
        })?;
        let default_config = device.default_output_config().map_err(|e| {
            RdpsndNativeError::new("default output config", RdpsndNativeErrorKind::AudioDevice).with_source(e)
        })?;
        debug!(?default_config);

        let mut rx = RxBuffer::new(rx);
        let config = StreamConfig {
            channels: rx_format.n_channels,
            sample_rate: rx_format.n_samples_per_sec,
            buffer_size: cpal::BufferSize::Default,
        };
        debug!(?config);

        let stream = device
            .build_output_stream_raw(
                &config,
                sample_format,
                move |data, _info: &cpal::OutputCallbackInfo| {
                    let data = data.bytes_mut();
                    rx.fill(data)
                },
                |error| error!(%error),
                None,
            )
            .map_err(|e| {
                RdpsndNativeError::new(
                    "building cpal output stream",
                    RdpsndNativeErrorKind::StreamBuild,
                )
                .with_source(e)
            })?;

        // cpal builds every stream paused. Without this the RDPSND channel
        // negotiates and receives audio while nothing is ever rendered, which
        // is the "connected but silent" failure mode this fork fixes.
        stream.play().map_err(|e| {
            RdpsndNativeError::new(
                "starting cpal output stream",
                RdpsndNativeErrorKind::StreamBuild,
            )
            .with_source(e)
        })?;

        Ok(Self {
            _dec_thread: dec_thread,
            stream,
        })
    }

    pub fn stream(&self) -> &Stream {
        &self.stream
    }
}

struct RxBuffer {
    receiver: Receiver<Vec<u8>>,
    last: Option<Vec<u8>>,
    idx: usize,
}

impl RxBuffer {
    fn new(receiver: Receiver<Vec<u8>>) -> Self {
        Self {
            receiver,
            last: None,
            idx: 0,
        }
    }

    /// Fills `data` with queued PCM, padding the tail with silence.
    ///
    /// This runs on cpal's realtime output callback, so it must never block:
    /// a blocking `recv` here stalls the device thread for as long as the
    /// remote side stays quiet. When no packet is queued we emit silence and
    /// let the next callback pick up the stream again.
    fn fill(&mut self, data: &mut [u8]) {
        let mut filled = 0;

        while filled < data.len() {
            if self.last.is_none() {
                match self.receiver.try_recv() {
                    Ok(rx) => {
                        trace!(rx.len = rx.len(), "Playback buffer received");
                        self.last = Some(rx);
                        self.idx = 0;
                    }
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => {
                        data[filled..].fill(0);
                        trace!("Playback rx underrun");
                        return;
                    }
                }
            }

            let Some(last) = self.last.as_ref() else {
                data[filled..].fill(0);
                return;
            };

            while self.idx < last.len() && filled < data.len() {
                data[filled] = last[self.idx];
                filled += 1;
                self.idx += 1;
            }

            // If all elements from last have been consumed, clear `self.last`
            if self.idx >= last.len() {
                self.last = None;
                self.idx = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    #[test]
    fn underrun_emits_silence_without_blocking() {
        let (_tx, rx) = channel();
        let mut buffer = RxBuffer::new(rx);
        let mut data = [0xAAu8; 16];
        let started = Instant::now();
        buffer.fill(&mut data);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "fill must not block the realtime audio callback"
        );
        assert_eq!(data, [0u8; 16]);
    }

    #[test]
    fn partial_packet_is_completed_with_silence() {
        let (tx, rx) = channel();
        let mut buffer = RxBuffer::new(rx);
        tx.send(vec![1, 2, 3, 4]).expect("send packet");
        let mut data = [0xAAu8; 8];
        buffer.fill(&mut data);
        assert_eq!(&data[..4], &[1, 2, 3, 4]);
        assert_eq!(&data[4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn leftover_bytes_continue_in_the_next_callback() {
        let (tx, rx) = channel();
        let mut buffer = RxBuffer::new(rx);
        tx.send(vec![1, 2, 3, 4, 5, 6]).expect("send packet");
        let mut first = [0u8; 4];
        buffer.fill(&mut first);
        assert_eq!(first, [1, 2, 3, 4]);
        let mut second = [0u8; 4];
        buffer.fill(&mut second);
        assert_eq!(&second[..2], &[5, 6]);
        assert_eq!(&second[2..], &[0, 0]);
    }

    #[test]
    fn queued_packets_are_drained_in_order() {
        let (tx, rx) = channel();
        let mut buffer = RxBuffer::new(rx);
        tx.send(vec![1, 2]).expect("send first packet");
        tx.send(vec![3, 4]).expect("send second packet");
        let mut data = [0u8; 4];
        buffer.fill(&mut data);
        assert_eq!(data, [1, 2, 3, 4]);
    }

    #[test]
    fn disconnected_sender_falls_back_to_silence() {
        let (tx, rx) = channel();
        let mut buffer = RxBuffer::new(rx);
        drop(tx);
        let mut data = [0xAAu8; 4];
        buffer.fill(&mut data);
        assert_eq!(data, [0u8; 4]);
    }
}
