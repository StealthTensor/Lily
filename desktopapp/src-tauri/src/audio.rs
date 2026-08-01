pub mod commands {
    use cpal::{
        traits::{DeviceTrait, HostTrait, StreamTrait},
        FromSample, Sample, Stream,
    };
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::{
        fs::{create_dir_all, File},
        io::BufWriter,
        path::PathBuf,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
    };
    use tauri::{command, AppHandle, Emitter, Manager, Runtime};
    use chrono::Local;

    type WavWriterHandle = Arc<Mutex<Option<WavWriter<BufWriter<File>>>>>;

    pub(crate) struct SafeStream(Stream);
    unsafe impl Send for SafeStream {}
    unsafe impl Sync for SafeStream {}

    pub struct AudioState {
        pub is_recording: Arc<AtomicBool>,
        pub save_path: Arc<Mutex<Option<PathBuf>>>,
        /// Holds the *same* handle the capture callback writes through, so the
        /// writer stays reachable from the audio thread for the whole recording.
        pub writer: Arc<Mutex<Option<WavWriterHandle>>>,
        pub stream: Arc<Mutex<Option<SafeStream>>>,
    }

    impl AudioState {
        pub fn new() -> Self {
            Self {
                is_recording: Arc::new(AtomicBool::new(false)),
                save_path: Arc::new(Mutex::new(None)),
                writer: Arc::new(Mutex::new(None)),
                stream: Arc::new(Mutex::new(None)),
            }
        }
    }

    #[command]
    pub async fn start_recording<R: Runtime>(
        app_handle: AppHandle<R>,
        state: tauri::State<'_, AudioState>,
    ) -> Result<(), String> {
        if state
            .is_recording
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Recording is already in progress.".into());
        }

        // Every failure past this point must clear the flag, otherwise the app
        // is stuck believing it is recording and can never start again.
        let result = start_capture(&app_handle, &state);
        if result.is_err() {
            state.is_recording.store(false, Ordering::SeqCst);
        }
        result
    }

    fn start_capture<R: Runtime>(
        app_handle: &AppHandle<R>,
        state: &tauri::State<'_, AudioState>,
    ) -> Result<(), String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or("No default input device available on your system.")?;

        let config = device
            .default_input_config()
            .map_err(|e| format!("Failed to get device config: {}", e))?;

        let save_dir = app_handle
            .path()
            .app_data_dir()
            .map_err(|e| e.to_string())?
            .join("audio_records");
        create_dir_all(&save_dir).map_err(|e| e.to_string())?;

        let timestamp = Local::now().format("%Y%m%d%H%M%S").to_string();
        let save_path = save_dir.join(format!("{}.wav", timestamp));

        let spec = WavSpec {
            channels: config.channels() as _,
            sample_rate: config.sample_rate() as _,
            bits_per_sample: (config.sample_format().sample_size() * 8) as _,
            sample_format: if config.sample_format().is_float() { SampleFormat::Float } else { SampleFormat::Int },
        };
        
        let writer = WavWriter::create(&save_path, spec).map_err(|e| e.to_string())?;
        let writer = Arc::new(Mutex::new(Some(writer)));
        let writer_clone = writer.clone();
        let app_clone = app_handle.clone();
        
        let err_fn = move |err| {
            eprintln!("an error occurred on stream: {}", err);
        };

        let stream = match config.sample_format() {
            cpal::SampleFormat::I8 => device.build_input_stream(
                config.clone().into(),
                move |data: &[i8], _: &_| write_input_data::<i8, i8, R>(data, &writer_clone, &app_clone),
                err_fn,
                None,
            ).map_err(|e| e.to_string())?,
            cpal::SampleFormat::I16 => device.build_input_stream(
                config.clone().into(),
                move |data: &[i16], _: &_| write_input_data::<i16, i16, R>(data, &writer_clone, &app_clone),
                err_fn,
                None,
            ).map_err(|e| e.to_string())?,
            cpal::SampleFormat::I32 => device.build_input_stream(
                config.clone().into(),
                move |data: &[i32], _: &_| write_input_data::<i32, i32, R>(data, &writer_clone, &app_clone),
                err_fn,
                None,
            ).map_err(|e| e.to_string())?,
            cpal::SampleFormat::F32 => device.build_input_stream(
                config.clone().into(),
                move |data: &[f32], _: &_| write_input_data::<f32, f32, R>(data, &writer_clone, &app_clone),
                err_fn,
                None,
            ).map_err(|e| e.to_string())?,
            _ => return Err("Unsupported sample format".into()),
        };

        stream.play().map_err(|e| e.to_string())?;

        *state.save_path.lock().unwrap() = Some(save_path);
        // Store the handle itself. Taking the WavWriter *out* of it here would
        // leave the capture callback holding an empty Option, silently writing
        // zero samples for the entire recording.
        *state.writer.lock().unwrap() = Some(writer);
        *state.stream.lock().unwrap() = Some(SafeStream(stream));

        Ok(())
    }

    #[command]
    pub async fn stop_recording(state: tauri::State<'_, AudioState>) -> Result<String, String> {
        if !state.is_recording.load(Ordering::SeqCst) {
            return Err("No recording in progress.".into());
        }
        state.is_recording.store(false, Ordering::SeqCst);

        // Drop the stream first so no callback can be mid-write when we
        // finalize the WAV header.
        if let Some(stream) = state.stream.lock().unwrap().take() {
            drop(stream.0);
        }

        if let Some(handle) = state.writer.lock().unwrap().take() {
            if let Some(writer) = handle.lock().unwrap().take() {
                writer.finalize().map_err(|e| e.to_string())?;
            }
        }

        let save_path = state
            .save_path
            .lock()
            .unwrap()
            .take()
            .ok_or("No save path set")?;

        Ok(save_path.to_string_lossy().to_string())
    }

    fn write_input_data<T, U, R: Runtime>(input: &[T], writer: &WavWriterHandle, app: &AppHandle<R>)
    where
        T: Sample,
        U: Sample + hound::Sample + FromSample<T>,
        f32: FromSample<T>,
    {
        if input.is_empty() {
            return;
        }

        let mut sum_sq = 0.0;

        if let Ok(mut guard) = writer.try_lock() {
            if let Some(writer) = guard.as_mut() {
                for &sample in input.iter() {
                    let s_f32: f32 = f32::from_sample(sample);
                    sum_sq += s_f32 * s_f32;
                    
                    let s_out: U = U::from_sample(sample);
                    writer.write_sample(s_out).ok();
                }
            }
        }
        
        let rms = (sum_sq / input.len() as f32).sqrt();
        let _ = app.emit("audio-level", rms);
    }
}
