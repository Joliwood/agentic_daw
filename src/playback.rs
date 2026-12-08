use std::{sync::mpsc, time::Duration};

use rodio::{OutputStream, OutputStreamBuilder, Sink, Source, buffer::SamplesBuffer};

use crate::{
    audio,
    project::{Project, Transport},
};

type Mix = Result<(Vec<f32>, audio::Meters), String>;

pub struct Playback {
    worker: mpsc::Sender<(u64, Project)>,
    rendered: mpsc::Receiver<(u64, Mix)>,
    requested: Option<u64>,
    stream: Option<OutputStream>,
    active: Option<Active>,
    beat: f64,
    sequence: Option<u64>,
    seek: u64,
}

struct Active {
    sink: Sink,
    revision: u64,
    sequence: u64,
    start: f64,
    bpm: f64,
    beats: f64,
    looping: bool,
    meters: audio::Meters,
}

impl Playback {
    pub fn new() -> Self {
        let (worker, requests) = mpsc::channel::<(u64, Project)>();
        let (results, rendered) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(mut request) = requests.recv() {
                while let Ok(newer) = requests.try_recv() {
                    request = newer;
                }
                let (revision, project) = request;
                let mut meters = audio::Meters::default();
                let mix = audio::mix(&project, Some(&mut meters)).map(|samples| {
                    let samples = samples
                        .into_iter()
                        .flatten()
                        .map(|sample| sample.clamp(-1.0, 1.0))
                        .collect();
                    (samples, meters)
                });
                if results.send((revision, mix)).is_err() {
                    break;
                }
            }
        });
        Self {
            worker,
            rendered,
            requested: None,
            stream: None,
            active: None,
            beat: 0.0,
            sequence: None,
            seek: 0,
        }
    }

    pub fn beat(&self) -> f64 {
        self.active.as_ref().map_or(self.beat, |active| {
            let beat = active.start + active.sink.get_pos().as_secs_f64() * active.bpm / 60.0;
            if active.looping {
                beat % active.beats
            } else {
                beat.min(active.beats)
            }
        })
    }

    pub fn meter(&self, channel: Option<u32>) -> [f32; 2] {
        self.active.as_ref().map_or([0.0; 2], |active| {
            active.meters.peak(channel, self.beat() * 60.0 / active.bpm)
        })
    }

    // True when a non-looping mix reaches its end.
    pub fn update(
        &mut self,
        project: &Project,
        revision: u64,
        t: &Transport,
    ) -> Result<bool, String> {
        let next_beat = if self.sequence.is_none() || self.seek != t.seek {
            t.beat
        } else {
            self.beat()
        };
        if self.seek != t.seek {
            self.active = None;
        }
        self.beat = next_beat;
        self.sequence = Some(t.sequence);
        self.seek = t.seek;
        if !t.playing {
            self.active = None;
            self.requested = None;
            while self.rendered.try_recv().is_ok() {}
            return Ok(false);
        }

        if let Some(active) = &self.active {
            if active.revision == revision && active.sequence == t.sequence {
                return Ok(active.sink.empty());
            }
        }
        if self.requested != Some(revision) {
            self.worker
                .send((revision, project.clone()))
                .map_err(|e| e.to_string())?;
            self.requested = Some(revision);
        }

        let mut current = None;
        while let Ok((ready_revision, mix)) = self.rendered.try_recv() {
            if ready_revision == revision {
                current = Some(mix);
            }
        }
        let Some(mix) = current else {
            return Ok(false);
        };
        self.requested = None;

        if self.stream.is_none() {
            self.stream =
                Some(OutputStreamBuilder::open_default_stream().map_err(|e| e.to_string())?);
        }
        let sink = Sink::connect_new(self.stream.as_ref().unwrap().mixer());
        let beats = project.beats();
        let start = if next_beat >= beats { 0.0 } else { next_beat };
        let offset = Duration::from_secs_f64(start * 60.0 / project.bpm);
        let (samples, meters) = mix?;
        let source = SamplesBuffer::new(2, audio::SAMPLE_RATE, samples);
        if t.looping {
            sink.append(source.repeat_infinite().skip_duration(offset));
        } else {
            sink.append(source.skip_duration(offset));
        }
        self.active = Some(Active {
            sink,
            revision,
            sequence: t.sequence,
            start,
            bpm: project.bpm,
            beats,
            looping: t.looping,
            meters,
        });
        Ok(false)
    }
}
