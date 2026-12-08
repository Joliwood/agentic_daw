use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub title: String,
    pub bpm: f64,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: u32,
    pub name: String,
    pub instrument: Instrument,
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Instrument {
    Sine,
    Triangle,
    Square,
    Audio,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub id: u32,
    pub name: String,
    pub start: f64,
    pub length: f64,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wav: Option<Arc<str>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub pitch: u8,
    pub start: f64,
    pub length: f64,
    pub velocity: f32,
}

impl Project {
    fn empty() -> Self {
        Self {
            title: "Untitled".into(),
            bpm: 112.0,
            tracks: Vec::new(),
        }
    }

    pub fn beats(&self) -> f64 {
        self.tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.start + c.length)
            .fold(4.0, f64::max)
    }

    fn validate(&self) -> Result<(), String> {
        use std::collections::HashSet;
        let mut ids = HashSet::new();
        let mut total_media = 0;
        valid_name(&self.title)?;
        if !(40.0..=240.0).contains(&self.bpm) || self.tracks.len() > 32 {
            return Err("Tempo must be 40–240 BPM, with a maximum of 32 tracks.".into());
        }
        if self.beats() * 60.0 / self.bpm > 180.0 {
            return Err("Projects are limited to three minutes.".into());
        }
        for track in &self.tracks {
            valid_name(&track.name)?;
            if track.id == 0
                || !ids.insert(track.id)
                || track.clips.len() > 128
                || !(0.0..=1.5).contains(&track.gain)
                || !(-1.0..=1.0).contains(&track.pan)
            {
                return Err("Invalid track, duplicate ID, or more than 128 clips.".into());
            }
            for clip in &track.clips {
                valid_name(&clip.name)?;
                if clip.id == 0
                    || !ids.insert(clip.id)
                    || !(0.0..=720.0).contains(&clip.start)
                    || !(0.01..=720.0).contains(&clip.length)
                    || clip.notes.len() > 512
                {
                    return Err("Invalid clip or more than 512 notes.".into());
                }
                if let Some(wav) = &clip.wav {
                    total_media += wav.len();
                    if total_media > 40 * 1024 * 1024 {
                        return Err("Encoded media is limited to 40 MiB in total.".into());
                    }
                }
                if (track.instrument == Instrument::Audio) != clip.wav.is_some()
                    || (clip.wav.is_some() && !clip.notes.is_empty())
                {
                    return Err("The clip type must match the track type.".into());
                }
                for n in &clip.notes {
                    if n.pitch > 127
                        || !(0.0..clip.length).contains(&n.start)
                        || !(0.01..=clip.length).contains(&n.length)
                        || n.start + n.length > clip.length + 1e-8
                        || !(0.0..=1.0).contains(&n.velocity)
                    {
                        return Err("Invalid note or note outside the clip.".into());
                    }
                }
            }
        }
        Ok(())
    }

    fn next_id(&self) -> Result<u32, String> {
        self.tracks
            .iter()
            .flat_map(|t| std::iter::once(t.id).chain(t.clips.iter().map(|c| c.id)))
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("No more IDs are available.".into())
    }

    fn track(&mut self, id: u32) -> Result<&mut Track, String> {
        self.tracks
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or("Track not found.".into())
    }

    fn clip_location(&self, id: u32) -> Result<(usize, usize), String> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(i, t)| t.clips.iter().position(|c| c.id == id).map(|j| (i, j)))
            .ok_or("Clip not found.".into())
    }

    pub fn summary(&self) -> Value {
        let tracks: Vec<_> = self
            .tracks
            .iter()
            .map(|t| {
                let clips: Vec<_> = t.clips.iter().map(|c| json!({
                "id": c.id, "name": c.name, "start": c.start, "length": c.length, "notes": c.notes
            })).collect();
                json!({"id":t.id,"name":t.name,"instrument":t.instrument,"gain":t.gain,
                "pan":t.pan,"mute":t.mute,"solo":t.solo,"clips":clips})
            })
            .collect();
        json!({"title":self.title,"bpm":self.bpm,"tracks":tracks,"beats":self.beats()})
    }
}

fn valid_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > 80 {
        return Err("The name must contain 1 to 80 characters.".into());
    }
    Ok(())
}

#[derive(Clone, Default, Serialize)]
pub struct Transport {
    pub playing: bool,
    pub beat: f64,
    pub looping: bool,
    pub sequence: u64,
    pub seek: u64,
}

pub struct Session {
    pub project: Project,
    instance: String,
    undo: Vec<Project>,
    redo: Vec<Project>,
    revision: u64,
    pub transport: Transport,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            project: Project::empty(),
            instance: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_string(),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            transport: Transport::default(),
        }
    }
}

fn required<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    optional(args, key)?.ok_or_else(|| format!("Missing required argument: {key}."))
}

fn optional<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<Option<T>, String> {
    args.get(key)
        .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("Argument {key}: {e}")))
        .transpose()
}

fn update<T: serde::de::DeserializeOwned>(
    field: &mut T,
    args: &Value,
    key: &str,
) -> Result<(), String> {
    if let Some(value) = optional(args, key)? {
        *field = value;
    }
    Ok(())
}

impl Session {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn snapshot(&self) -> Value {
        json!({"project":self.project.summary(),"instance":self.instance,"revision":self.revision,"transport":self.transport,
            "canUndo":!self.undo.is_empty(),"canRedo":!self.redo.is_empty()})
    }

    fn commit(&mut self, project: Project) -> Result<(), String> {
        project.validate()?;
        self.undo
            .push(std::mem::replace(&mut self.project, project));
        if self.undo.len() > 20 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
        Ok(())
    }

    pub fn execute(&mut self, action: &str, a: &Value) -> Result<Value, String> {
        if !a.is_object() {
            return Err("Expected a JSON object.".into());
        }
        if optional::<u64>(a, "expected_revision")?.is_some_and(|r| r != self.revision) {
            return Err("The project changed. Try again after it synchronizes.".into());
        }
        match action {
            "get_project" => return Ok(self.snapshot()),
            "transport" => {
                let mut next = self.transport.clone();
                update(&mut next.playing, a, "playing")?;
                update(&mut next.looping, a, "looping")?;
                if let Some(beat) = optional(a, "beat")? {
                    next.beat = beat;
                    next.seek += 1;
                }
                if !(0.0..=720.0).contains(&next.beat) {
                    return Err("Invalid position.".into());
                }
                next.sequence += 1;
                self.transport = next;
                return Ok(self.snapshot());
            }
            "undo" | "redo" => {
                let (from, to) = if action == "undo" {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                if let Some(project) = from.pop() {
                    to.push(std::mem::replace(&mut self.project, project));
                    self.revision += 1;
                }
                return Ok(self.snapshot());
            }
            _ => {}
        }

        let mut p = self.project.clone();
        let mut created = None;
        match action {
            "new_project" => p = Project::empty(),
            "load_demo" => p = demo(),
            "open_project" => {
                p = required(a, "project")?;
                p.validate()?;
                for clip in p.tracks.iter().flat_map(|t| &t.clips) {
                    if let Some(wav) = &clip.wav {
                        crate::audio::decode(wav)?;
                    }
                }
            }
            "set_project" => {
                update(&mut p.title, a, "title")?;
                update(&mut p.bpm, a, "bpm")?;
            }
            "add_track" => {
                let id = p.next_id()?;
                p.tracks.push(Track {
                    id,
                    name: required(a, "name")?,
                    instrument: required(a, "instrument")?,
                    gain: 0.75,
                    pan: 0.0,
                    mute: false,
                    solo: false,
                    clips: Vec::new(),
                });
                created = Some(id);
            }
            "set_track" => {
                let t = p.track(required(a, "track_id")?)?;
                update(&mut t.name, a, "name")?;
                update(&mut t.gain, a, "gain")?;
                update(&mut t.pan, a, "pan")?;
                update(&mut t.mute, a, "mute")?;
                update(&mut t.solo, a, "solo")?;
                update(&mut t.instrument, a, "instrument")?;
            }
            "remove_track" => {
                let id = required(a, "track_id")?;
                p.track(id)?;
                p.tracks.retain(|t| t.id != id);
            }
            "add_clip" | "import_wav" => {
                let bpm = p.bpm;
                let track_id = match optional(a, "track_id")? {
                    Some(id) => id,
                    None if action == "import_wav" => {
                        let id = p.next_id()?;
                        p.tracks.push(Track {
                            id,
                            name: "Audio".into(),
                            instrument: Instrument::Audio,
                            gain: 0.75,
                            pan: 0.0,
                            mute: false,
                            solo: false,
                            clips: Vec::new(),
                        });
                        id
                    }
                    None => return Err("Missing required argument: track_id.".into()),
                };
                let id = p.next_id()?;
                let t = p.track(track_id)?;
                let (length, wav) = if action == "import_wav" {
                    let wav: Arc<str> = required(a, "wav")?;
                    let frames = crate::audio::decode(&wav)?;
                    (frames.seconds() * bpm / 60.0, Some(wav))
                } else {
                    (required(a, "length")?, None)
                };
                t.clips.push(Clip {
                    id,
                    name: required(a, "name")?,
                    start: required(a, "start")?,
                    length,
                    wav,
                    notes: optional(a, "notes")?.unwrap_or_default(),
                });
                created = Some(id);
            }
            "set_clip" | "remove_clip" | "duplicate_clip" | "set_notes" => {
                let (i, j) = p.clip_location(required(a, "clip_id")?)?;
                match action {
                    "remove_clip" => {
                        p.tracks[i].clips.remove(j);
                    }
                    "duplicate_clip" => {
                        let mut clip = p.tracks[i].clips[j].clone();
                        clip.id = p.next_id()?;
                        clip.start = optional(a, "start")?.unwrap_or(clip.start + clip.length);
                        created = Some(clip.id);
                        p.tracks[i].clips.push(clip);
                    }
                    "set_notes" => {
                        if p.tracks[i].instrument == Instrument::Audio {
                            return Err("Audio tracks do not contain notes.".into());
                        }
                        p.tracks[i].clips[j].notes = required(a, "notes")?;
                    }
                    _ => {
                        let clip = &mut p.tracks[i].clips[j];
                        update(&mut clip.name, a, "name")?;
                        update(&mut clip.length, a, "length")?;
                        update(&mut clip.start, a, "start")?;
                        if let Some(id) = optional(a, "track_id")? {
                            if id != p.tracks[i].id {
                                let clip = p.tracks[i].clips.remove(j);
                                p.track(id)?.clips.push(clip);
                            }
                        }
                    }
                }
            }
            _ => return Err(format!("Unknown command: {action}.")),
        }
        self.commit(p)?;
        if matches!(action, "new_project" | "open_project" | "load_demo") {
            self.transport = Transport {
                sequence: self.transport.sequence + 1,
                seek: self.transport.seek + 1,
                ..Transport::default()
            };
        }
        let mut result = self.snapshot();
        if let Some(id) = created {
            result["createdId"] = json!(id);
            if let Some(track) = self
                .project
                .tracks
                .iter()
                .find(|t| t.clips.iter().any(|c| c.id == id))
            {
                result["createdTrackId"] = json!(track.id);
            }
        }
        Ok(result)
    }
}

fn demo() -> Project {
    let mut p = Project {
        title: "Night Line".into(),
        bpm: 112.0,
        tracks: Vec::new(),
    };
    let parts = [
        ("Chords", Instrument::Triangle, 0.34, -0.2),
        ("Bass", Instrument::Sine, 0.52, 0.0),
        ("Arpeggio", Instrument::Triangle, 0.24, 0.25),
    ];
    let chords = [
        [57, 60, 64, 67],
        [53, 57, 60, 64],
        [48, 55, 60, 64],
        [55, 59, 62, 65],
    ];
    for (i, (name, instrument, gain, pan)) in parts.into_iter().enumerate() {
        let mut clips = Vec::new();
        for (bar, chord) in chords.iter().enumerate() {
            let notes = match i {
                0 => chord
                    .iter()
                    .map(|&pitch| Note {
                        pitch,
                        start: 0.0,
                        length: 3.8,
                        velocity: 0.65,
                    })
                    .collect(),
                1 => (0..4)
                    .map(|beat| Note {
                        pitch: chord[0] - 12,
                        start: beat as f64,
                        length: 0.65,
                        velocity: 0.85,
                    })
                    .collect(),
                _ => (0..8)
                    .map(|step| Note {
                        pitch: chord[step % 4] + 12,
                        start: step as f64 / 2.0,
                        length: 0.36,
                        velocity: 0.7,
                    })
                    .collect(),
            };
            clips.push(Clip {
                id: (10 + i * 4 + bar) as u32,
                name: name.into(),
                start: bar as f64 * 4.0,
                length: 4.0,
                notes,
                wav: None,
            });
        }
        p.tracks.push(Track {
            id: i as u32 + 1,
            name: name.into(),
            instrument,
            gain,
            pan,
            mute: false,
            solo: false,
            clips,
        });
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    #[test]
    fn invalid_import_preserves_project_and_valid_import_undoes_in_one_step() {
        let mut session = Session::default();
        assert!(
            session
                .execute(
                    "import_wav",
                    &json!({
                        "name":"Test","start":0,"wav":"invalid"
                    })
                )
                .is_err()
        );
        assert_eq!(session.revision(), 0);
        assert!(session.project.tracks.is_empty());

        let mut source = Session::default();
        source.execute("load_demo", &json!({})).unwrap();
        let data = crate::audio::render(&source.project).unwrap();
        let imported = session
            .execute(
                "import_wav",
                &json!({
                    "name":"Test","start":0,"wav":STANDARD.encode(data)
                }),
            )
            .unwrap();
        assert_eq!(imported["createdTrackId"], 1);
        assert_eq!(session.project.tracks[0].clips.len(), 1);
        session.execute("undo", &json!({})).unwrap();
        assert!(session.project.tracks.is_empty());
    }

    #[test]
    fn stale_note_write_preserves_the_newer_edit() {
        let mut session = Session::default();
        session.execute("load_demo", &json!({})).unwrap();
        session
            .execute("set_notes", &json!({"clip_id": 10, "notes": []}))
            .unwrap();
        assert!(
            session
                .execute(
                    "set_notes",
                    &json!({
                        "clip_id":10,"expected_revision":1,
                        "notes":[{"pitch":60,"start":0,"length":1,"velocity":0.8}]
                    })
                )
                .is_err()
        );
        assert_eq!(session.revision(), 2);
        assert!(session.project.tracks[0].clips[0].notes.is_empty());
    }
}
