//! Rodio mixes on a worker. The device callback consumes complete frames only.
use ringbuf::{HeapRb, traits::*};
use rodio::{
    cpal::{
        self,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    },
    mixer::{Mixer, mixer},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) struct Output {
    pub mixer: Mixer,
    pub fault: Arc<AtomicBool>,
    _stream: cpal::Stream,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Output {
    pub fn open() -> anyhow::Result<Self> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| anyhow::anyhow!("No default audio device"))?;
        let config = device.default_output_config()?;
        use cpal::SampleFormat::*;
        match config.sample_format() {
            F32 => Self::build::<f32>(&device, config.into()),
            F64 => Self::build::<f64>(&device, config.into()),
            I16 => Self::build::<i16>(&device, config.into()),
            I32 => Self::build::<i32>(&device, config.into()),
            U16 => Self::build::<u16>(&device, config.into()),
            I8 => Self::build::<i8>(&device, config.into()),
            U8 => Self::build::<u8>(&device, config.into()),
            U32 => Self::build::<u32>(&device, config.into()),
            other => anyhow::bail!("Unsupported output format {other:?}"),
        }
    }
    fn build<T: cpal::SizedSample + cpal::FromSample<f32> + Send + 'static>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
    ) -> anyhow::Result<Self> {
        let channels = usize::from(config.channels);
        let rate = config.sample_rate.0;
        anyhow::ensure!(
            (1..=64).contains(&channels) && (8000..=768000).contains(&rate),
            "Invalid device configuration"
        );
        let (mixer, mut samples) = mixer(config.channels, rate);
        let (mut tx, mut rx) = HeapRb::<T>::new(channels * (rate as usize / 25).max(2048)).split();
        let fault = Arc::new(AtomicBool::new(false));
        let failed = fault.clone();
        let stream = device.build_output_stream(
            &config,
            move |out: &mut [T], _| {
                let n = out.len().min(rx.occupied_len()) / channels * channels;
                let copied = rx.pop_slice(&mut out[..n]);
                out[copied..].fill(T::EQUILIBRIUM);
            },
            move |_| failed.store(true, Ordering::Release),
            None,
        )?;
        stream.play()?;
        let stop = fault.clone();
        let worker = std::thread::Builder::new()
            .name("presa-mixer".into())
            .spawn(move || {
                let mut block = vec![T::EQUILIBRIUM; channels * 256];
                while !stop.load(Ordering::Acquire) {
                    let capacity = tx.vacant_len().min(block.len()) / channels * channels;
                    let mut used: usize = 0;
                    for sample in &mut block[..capacity] {
                        let Some(value) = samples.next() else { break };
                        *sample = T::from_sample(value);
                        used += 1;
                    }
                    if used == 0 {
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    let aligned = used.div_ceil(channels) * channels;
                    block[used..aligned].fill(T::EQUILIBRIUM);
                    tx.push_slice(&block[..aligned]);
                }
            })?;
        Ok(Self {
            mixer,
            fault,
            _stream: stream,
            worker: Some(worker),
        })
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.fault.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            super::finish_thread(worker, "audio mixer", Duration::from_millis(250));
        }
    }
}
