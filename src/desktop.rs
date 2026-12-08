use std::{fs, time::Duration};

use actix_web::web;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, pos2, vec2};
use serde_json::{Value, json};

use crate::{
    State, audio,
    playback::Playback,
    project::{Clip, Instrument, Project, Track, Transport},
};

const ROW: f32 = 53.0;
const HEADER: f32 = 165.0;
const BEAT_GRID: f64 = 0.25;
const ACCENT: Color32 = Color32::from_rgb(160, 230, 182);
const COLORS: [Color32; 12] = [
    Color32::from_rgb(130, 195, 220),
    Color32::from_rgb(183, 162, 242),
    Color32::from_rgb(238, 174, 123),
    Color32::from_rgb(126, 202, 172),
    Color32::from_rgb(231, 154, 179),
    Color32::from_rgb(222, 209, 137),
    Color32::from_rgb(119, 204, 207),
    Color32::from_rgb(244, 148, 146),
    Color32::from_rgb(164, 194, 129),
    Color32::from_rgb(151, 174, 231),
    Color32::from_rgb(209, 157, 213),
    Color32::from_rgb(206, 178, 149),
];

pub fn run(state: web::Data<State>, connection: String) -> eframe::Result<()> {
    eframe::run_native(
        "Agentic DAW",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1280.0, 800.0])
                .with_min_inner_size([850.0, 600.0]),
            ..Default::default()
        },
        Box::new(move |app| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = Color32::from_rgb(23, 26, 34);
            visuals.window_fill = Color32::from_rgb(25, 29, 38);
            visuals.selection.bg_fill = Color32::from_rgb(46, 81, 69);
            app.egui_ctx.set_visuals(visuals);
            Ok(Box::new(Desktop::new(state, connection)))
        }),
    )
}

struct Desktop {
    state: web::Data<State>,
    playback: Playback,
    connection: String,
    status: String,
    error: bool,
    selection: Option<(u32, Option<u32>)>,
    note: Option<usize>,
    mixer: bool,
    beat_width: f32,
    note_length: f64,
    grid_pitch: u8,
    title: String,
    title_revision: Option<u64>,
    rename: String,
    rename_source: String,
    rename_id: Option<u32>,
    clip_drag: Option<(u32, f32)>,
}

impl Desktop {
    fn new(state: web::Data<State>, connection: String) -> Self {
        Self {
            state,
            playback: Playback::new(),
            connection,
            status: "Ready".into(),
            error: false,
            selection: None,
            note: None,
            mixer: false,
            beat_width: 48.0,
            note_length: 0.5,
            grid_pitch: 72,
            title: String::new(),
            title_revision: None,
            rename: String::new(),
            rename_source: String::new(),
            rename_id: None,
            clip_drag: None,
        }
    }

    fn result<T>(&mut self, result: Result<T, String>) -> Option<T> {
        match result {
            Ok(value) => {
                self.error = false;
                self.status = "Ready".into();
                Some(value)
            }
            Err(error) => {
                self.error = true;
                self.status = error;
                None
            }
        }
    }

    fn execute(&mut self, command: &str, args: Value) -> Option<Value> {
        let result = self.state.session().execute(command, &args);
        self.result(result)
    }

    fn select(&mut self, track: &Track, clip: Option<&Clip>) {
        self.selection = Some((track.id, clip.map(|c| c.id)));
        self.note = None;
        self.grid_pitch = clip
            .and_then(|c| c.notes.iter().map(|note| note.pitch).max())
            .map_or(72, |pitch| pitch.saturating_add(2).min(127));
    }

    fn new_clip(&mut self, track: &Track, start: f64) {
        if let Some(value) = self.execute(
            "add_clip",
            json!({
                "track_id":track.id, "name":"New clip", "length":4.0, "start":start
            }),
        ) {
            self.selection = Some((track.id, id_from(&value, "createdId")));
            self.note = None;
            self.grid_pitch = 72;
        }
    }

    fn add_track(&mut self, instrument: Instrument) {
        let name = if instrument == Instrument::Audio {
            "Audio"
        } else {
            "Instrument"
        };
        if let Some(value) = self.execute("add_track", json!({"name":name,"instrument":instrument}))
        {
            self.selection = id_from(&value, "createdId").map(|id| (id, None));
            self.note = None;
        }
    }

    fn toggle_play(&mut self, transport: &Transport) {
        if transport.playing {
            self.execute(
                "transport",
                json!({"playing":false, "beat":self.playback.beat()}),
            );
        } else {
            self.execute("transport", json!({"playing":true}));
        }
    }

    fn save_project(&mut self, project: &Project) {
        let path = rfd::FileDialog::new()
            .add_filter("Agentic DAW project", &["json"])
            .set_file_name("project.adaw.json")
            .save_file();
        if let Some(path) = path {
            let result = serde_json::to_vec_pretty(&json!({"format":1,"project":project}))
                .map_err(|e| e.to_string())
                .and_then(|bytes| fs::write(&path, bytes).map_err(|e| e.to_string()));
            if self.result(result).is_some() {
                self.status = format!("Project saved · {}", path.display());
            }
        }
    }

    fn open_project(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Agentic DAW project", &["json"])
            .pick_file()
        else {
            return;
        };
        let result = read_file(&path, 45 * 1024 * 1024).and_then(|bytes| {
            let data: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if data["format"] != 1 {
                return Err("Unsupported project format.".into());
            }
            Ok(json!({"project":data["project"]}))
        });
        if let Some(value) = self.result(result) {
            if self.execute("open_project", value).is_some() {
                self.selection = None;
            }
        }
    }

    fn import_wav(&mut self, track: Option<u32>, start: f64) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("WAV audio", &["wav"])
            .pick_file()
        else {
            return;
        };
        let result = read_file(&path, 30 * 1024 * 1024);
        let Some(bytes) = self.result(result) else {
            return;
        };
        let name: String = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .take(80)
            .collect();
        let mut args = json!({"name":name,"start":start,"wav":STANDARD.encode(bytes)});
        if let Some(id) = track {
            args["track_id"] = json!(id);
        }
        if let Some(value) = self.execute("import_wav", args) {
            self.selection =
                id_from(&value, "createdTrackId").map(|id| (id, id_from(&value, "createdId")));
            self.note = None;
        }
    }

    fn export(&mut self, project: &Project) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("WAV audio", &["wav"])
            .set_file_name("mix.wav")
            .save_file()
        else {
            return;
        };
        let result = audio::render(project)
            .and_then(|bytes| fs::write(&path, bytes).map_err(|e| e.to_string()));
        if self.result(result).is_some() {
            self.status = format!("WAV exported · {}", path.display());
        }
    }

    fn toolbar(&mut self, ctx: &egui::Context, frame: &View) {
        if self.title_revision != Some(frame.revision) {
            let title_id = egui::Id::new("project-title");
            if !ctx.memory(|m| m.has_focus(title_id)) {
                self.title.clone_from(&frame.project.title);
            }
            self.title_revision = Some(frame.revision);
        }

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Agentic DAW");
                ui.separator();
                let title = ui.add(
                    egui::TextEdit::singleline(&mut self.title)
                        .id(egui::Id::new("project-title"))
                        .desired_width(140.0)
                        .char_limit(80),
                );
                if (title.lost_focus()
                    || (title.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                    && self.title != frame.project.title
                {
                    if self
                        .execute("set_project", json!({"title":self.title}))
                        .is_none()
                    {
                        self.title.clone_from(&frame.project.title);
                    }
                }
                if ui.button("New").clicked() && self.execute("new_project", json!({})).is_some() {
                    self.selection = None;
                }
                if ui.button("Open…").clicked() {
                    self.open_project();
                }
                if ui.button("Save").clicked() {
                    self.save_project(&frame.project);
                }
                if ui.button("Demo").clicked() && self.execute("load_demo", json!({})).is_some() {
                    self.selection = None;
                }
                if ui.button("Export WAV…").clicked() {
                    self.export(&frame.project);
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.button("Start").clicked() {
                    self.execute("transport", json!({"beat":0.0}));
                }
                if ui
                    .button(if frame.transport.playing {
                        "Pause"
                    } else {
                        "Play"
                    })
                    .clicked()
                {
                    self.toggle_play(&frame.transport);
                }
                if ui.button("Stop").clicked() {
                    self.execute("transport", json!({"playing":false,"beat":0.0}));
                }
                if ui
                    .selectable_label(frame.transport.looping, "Loop")
                    .clicked()
                {
                    self.execute("transport", json!({"looping":!frame.transport.looping}));
                }
                let beat = self.playback.beat();
                ui.label(
                    egui::RichText::new(format!(
                        "{:03}.{}.{:02}",
                        beat as u32 / 4 + 1,
                        beat as u32 % 4 + 1,
                        (beat.fract() * 100.0) as u32
                    ))
                    .monospace()
                    .color(ACCENT),
                );
                let mut bpm = frame.project.bpm;
                let control = ui.add(
                    egui::DragValue::new(&mut bpm)
                        .speed(0.25)
                        .range(40.0..=240.0)
                        .suffix(" BPM"),
                );
                if control.changed() {
                    self.execute("set_project", json!({"bpm":bpm}));
                }
                ui.separator();
                if ui
                    .add_enabled(frame.undo, egui::Button::new("Undo"))
                    .clicked()
                {
                    self.execute("undo", json!({}));
                }
                if ui
                    .add_enabled(frame.redo, egui::Button::new("Redo"))
                    .clicked()
                {
                    self.execute("redo", json!({}));
                }
            });
        });
    }

    fn arrangement(&mut self, ui: &mut egui::Ui, project: &Project) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Arrangement");
            if ui.button("+ Instrument").clicked() {
                self.add_track(Instrument::Triangle);
            }
            if ui.button("+ Audio").clicked() {
                self.add_track(Instrument::Audio);
            }
            if ui.button("Import WAV…").clicked() {
                let audio_track = self
                    .selection
                    .and_then(|(id, _)| {
                        project
                            .tracks
                            .iter()
                            .find(|t| t.id == id && t.instrument == Instrument::Audio)
                    })
                    .map(|t| t.id);
                self.import_wav(audio_track, snap(self.playback.beat()));
            }
            ui.add(egui::Slider::new(&mut self.beat_width, 20.0..=104.0).text("Zoom"));
        });
        ui.separator();
        let width = self.beat_width;
        let beats = ((project.beats() + 8.0) / 4.0).ceil().max(12.0) as usize * 4;
        let size = vec2(
            HEADER + beats as f32 * width,
            (24.0 + ROW * project.tracks.len() as f32).max(ui.available_height()),
        );
        egui::ScrollArea::both()
            .id_salt("timeline")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let left = area.left() + HEADER;
                let x = |beat: f64| left + beat as f32 * width;
                let painter = ui.painter_at(area);
                painter.rect_filled(area, 0, Color32::from_rgb(18, 21, 28));
                for beat in 0..=beats {
                    let px = x(beat as f64);
                    let shade = if beat % 4 == 0 { 53 } else { 35 };
                    painter.line_segment(
                        [pos2(px, area.top()), pos2(px, area.bottom())],
                        Stroke::new(1.0_f32, Color32::from_gray(shade)),
                    );
                    if beat % 4 == 0 && beat < beats {
                        painter.text(
                            pos2(px + 5.0, area.top() + 5.0),
                            Align2::LEFT_TOP,
                            (beat / 4 + 1).to_string(),
                            FontId::monospace(11.0),
                            Color32::LIGHT_GRAY,
                        );
                    }
                }
                let ruler = Rect::from_min_max(
                    pos2(left, area.top()),
                    pos2(area.right(), area.top() + 24.0),
                );
                let hit = ui.interact(ruler, ui.id().with("ruler"), Sense::click());
                if hit.clicked() {
                    if let Some(pointer) = hit.interact_pointer_pos() {
                        self.execute(
                            "transport",
                            json!({"beat":snap((pointer.x - left) as f64 / width as f64)}),
                        );
                    }
                }
                for (index, track) in project.tracks.iter().enumerate() {
                    let y = area.top() + 24.0 + index as f32 * ROW;
                    let accent = track_color(track);
                    let header =
                        Rect::from_min_size(pos2(area.left(), y), vec2(HEADER - 1.0, ROW - 1.0));
                    let selected = self.selection.is_some_and(|(id, _)| id == track.id);
                    let fill = track_background(accent, selected);
                    painter.rect_filled(header, 0, fill);
                    painter.rect_filled(
                        Rect::from_min_size(header.min, vec2(3.0, ROW - 1.0)),
                        0,
                        accent,
                    );
                    painter.with_clip_rect(header.shrink(5.0)).text(
                        header.left_center() + vec2(10.0, -7.0),
                        Align2::LEFT_CENTER,
                        &track.name,
                        FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                    painter.text(
                        header.left_center() + vec2(10.0, 12.0),
                        Align2::LEFT_CENTER,
                        format!(
                            "{}  {}{}",
                            instrument_name(track.instrument),
                            if track.mute { " · M" } else { "" },
                            if track.solo { " · S" } else { "" }
                        ),
                        FontId::proportional(11.0),
                        Color32::LIGHT_GRAY,
                    );
                    if ui
                        .interact(header, ui.id().with(("track", track.id)), Sense::click())
                        .clicked()
                    {
                        self.select(track, None);
                    }
                    let lane = Rect::from_min_max(pos2(left, y), pos2(area.right(), y + ROW));
                    painter.rect_filled(
                        lane,
                        0,
                        Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            if selected { 27 } else { 16 },
                        ),
                    );
                    painter.hline(
                        lane.x_range(),
                        lane.bottom(),
                        Stroke::new(1.0_f32, Color32::from_gray(51)),
                    );
                    let lane_hit =
                        ui.interact(lane, ui.id().with(("lane", track.id)), Sense::click());
                    if lane_hit.double_clicked() {
                        if let Some(pointer) = lane_hit.interact_pointer_pos() {
                            let start = snap((pointer.x - left) as f64 / width as f64);
                            if track.instrument == Instrument::Audio {
                                self.import_wav(Some(track.id), start);
                            } else {
                                self.new_clip(track, start);
                            }
                        }
                    }
                    for clip in &track.clips {
                        let rect = Rect::from_min_size(
                            pos2(x(clip.start), y + 5.0),
                            vec2((clip.length as f32 * width - 2.0).max(4.0), ROW - 10.0),
                        );
                        let hit = ui.interact(
                            rect,
                            ui.id().with(("clip", clip.id)),
                            Sense::click_and_drag(),
                        );
                        if hit.clicked() || hit.drag_started() {
                            self.select(track, Some(clip));
                        }
                        if hit.drag_started() {
                            let origin = ui.input(|input| input.pointer.press_origin());
                            self.clip_drag =
                                origin.map(|pointer| (clip.id, pointer.x - rect.left()));
                        }
                        let destination = self
                            .clip_drag
                            .filter(|(id, _)| *id == clip.id)
                            .zip(hit.interact_pointer_pos())
                            .map(|((_, offset), pointer)| (pointer.x - offset).max(left));
                        if hit.drag_stopped() {
                            if let Some(px) = destination {
                                let start = snap((px - left) as f64 / width as f64);
                                self.execute("set_clip", json!({"clip_id":clip.id,"start":start}));
                            }
                            self.clip_drag = None;
                        }
                        let display = destination
                            .filter(|_| hit.dragged())
                            .map_or(rect, |px| rect.translate(vec2(px - rect.left(), 0.0)));
                        let selected_clip = self.selection == Some((track.id, Some(clip.id)));
                        painter.rect(
                            display,
                            4,
                            accent.gamma_multiply(if selected_clip { 0.36 } else { 0.24 }),
                            Stroke::new(if selected_clip { 2.0_f32 } else { 1.0_f32 }, accent),
                            egui::StrokeKind::Inside,
                        );
                        let inside = painter.with_clip_rect(display.shrink(2.0));
                        inside.text(
                            display.left_top() + vec2(5.0, 4.0),
                            Align2::LEFT_TOP,
                            &clip.name,
                            FontId::proportional(12.0),
                            Color32::WHITE,
                        );
                        if clip.wav.is_some() {
                            inside.text(
                                display.left_bottom() + vec2(5.0, -4.0),
                                Align2::LEFT_BOTTOM,
                                "WAV",
                                FontId::monospace(10.0),
                                accent,
                            );
                        }
                        let low = clip.notes.iter().map(|n| n.pitch).min().unwrap_or(60);
                        let high = clip.notes.iter().map(|n| n.pitch).max().unwrap_or(60);
                        for note in &clip.notes {
                            let y = display.bottom()
                                - 6.0
                                - f32::from(note.pitch - low) * 17.0
                                    / f32::from((high - low).max(1));
                            let begin = display.left() + note.start as f32 * width;
                            inside.line_segment(
                                [pos2(begin, y), pos2(begin + note.length as f32 * width, y)],
                                Stroke::new(1.5_f32, accent),
                            );
                        }
                    }
                }
                if project.tracks.is_empty() {
                    painter.text(
                        area.left_top() + vec2(14.0, 47.0),
                        Align2::LEFT_TOP,
                        "Add a track or open the demo project.",
                        FontId::proportional(14.0),
                        Color32::LIGHT_GRAY,
                    );
                }
                let head = x(self.playback.beat());
                painter.line_segment(
                    [pos2(head, area.top()), pos2(head, area.bottom())],
                    Stroke::new(1.5_f32, ACCENT),
                );
            });
    }
}

impl Desktop {
    fn inspector(&mut self, ctx: &egui::Context, frame: &View) {
        egui::SidePanel::right("inspector")
            .default_width(223.0)
            .show(ctx, |ui| {
                ui.heading("Inspector");
                ui.separator();
                let Some((track, clip)) = self.selected(&frame.project) else {
                    ui.label("Select a track or clip.");
                    return;
                };
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading(&track.name);
                    ui.label(instrument_name(track.instrument));
                    self.mix_controls(ui, track);
                    if track.instrument != Instrument::Audio {
                        let mut instrument = track.instrument;
                        egui::ComboBox::from_id_salt(("instrument", track.id))
                            .selected_text(instrument_name(instrument))
                            .show_ui(ui, |ui| {
                                for choice in
                                    [Instrument::Sine, Instrument::Triangle, Instrument::Square]
                                {
                                    ui.selectable_value(
                                        &mut instrument,
                                        choice,
                                        instrument_name(choice),
                                    );
                                }
                            });
                        if instrument != track.instrument {
                            self.execute(
                                "set_track",
                                json!({"track_id":track.id,"instrument":instrument}),
                            );
                        }
                        if ui.button("+ Clip").clicked() {
                            self.new_clip(track, snap(self.playback.beat()));
                        }
                    }

                    ui.separator();
                    let (id, name) =
                        clip.map_or((track.id, track.name.as_str()), |c| (c.id, c.name.as_str()));
                    if self.rename_id != Some(id)
                        || (self.rename_source != name
                            && !ui.memory(|m| m.has_focus(egui::Id::new("rename-selection"))))
                    {
                        self.rename = name.to_owned();
                        self.rename_source = name.to_owned();
                        self.rename_id = Some(id);
                    }
                    ui.label(if clip.is_some() {
                        "Clip name"
                    } else {
                        "Track name"
                    });
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.rename)
                            .id(egui::Id::new("rename-selection"))
                            .char_limit(80),
                    );
                    if (field.lost_focus()
                        || (field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                        && self.rename != name
                    {
                        if clip.is_some() {
                            self.execute("set_clip", json!({"clip_id":id,"name":self.rename}));
                        } else {
                            self.execute("set_track", json!({"track_id":id,"name":self.rename}));
                        }
                    }

                    if let Some(clip) = clip {
                        let mut start = clip.start + 1.0;
                        let mut length = clip.length;
                        ui.horizontal(|ui| {
                            ui.label("Start");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut start)
                                        .range(1.0..=721.0)
                                        .speed(0.25),
                                )
                                .changed()
                            {
                                self.execute(
                                    "set_clip",
                                    json!({"clip_id":clip.id,"start":start - 1.0}),
                                );
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Length");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut length)
                                        .range(0.01..=720.0)
                                        .speed(0.05),
                                )
                                .changed()
                            {
                                self.execute(
                                    "set_clip",
                                    json!({"clip_id":clip.id,"length":length}),
                                );
                            }
                        });
                        if ui.button("Duplicate").clicked() {
                            if let Some(result) =
                                self.execute("duplicate_clip", json!({"clip_id":clip.id}))
                            {
                                self.selection = Some((track.id, id_from(&result, "createdId")));
                                self.note = None;
                            }
                        }
                        if ui.button("Delete clip").clicked() {
                            self.execute("remove_clip", json!({"clip_id":clip.id}));
                            self.select(track, None);
                        }
                    } else if ui.button("Delete track").clicked() {
                        self.execute("remove_track", json!({"track_id":track.id}));
                        self.selection = None;
                    }
                });
            });
    }

    fn selected<'a>(&self, project: &'a Project) -> Option<(&'a Track, Option<&'a Clip>)> {
        let (track, clip) = self.selection?;
        let track = project.tracks.iter().find(|t| t.id == track)?;
        Some((
            track,
            clip.and_then(|id| track.clips.iter().find(|c| c.id == id)),
        ))
    }

    fn mix_controls(&mut self, ui: &mut egui::Ui, track: &Track) {
        let mut gain = track.gain;
        let mut pan = track.pan;
        if ui
            .add(egui::Slider::new(&mut gain, 0.0..=1.5).text("Volume"))
            .changed()
        {
            self.execute("set_track", json!({"track_id":track.id,"gain":gain}));
        }
        if ui
            .add(egui::Slider::new(&mut pan, -1.0..=1.0).text("Pan"))
            .changed()
        {
            self.execute("set_track", json!({"track_id":track.id,"pan":pan}));
        }
        ui.horizontal(|ui| {
            if ui.selectable_label(track.mute, "Mute").clicked() {
                self.execute("set_track", json!({"track_id":track.id,"mute":!track.mute}));
            }
            if ui.selectable_label(track.solo, "Solo").clicked() {
                self.execute("set_track", json!({"track_id":track.id,"solo":!track.solo}));
            }
        });
    }

    fn mixer_console(&mut self, ui: &mut egui::Ui, project: &Project) {
        let meter_height = (ui.available_height() - 144.0).clamp(64.0, 360.0);
        let bank_width = (ui.available_width() - 108.0).max(120.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(bank_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(bank_width);
                    egui::ScrollArea::horizontal()
                        .id_salt("mixer-channels")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                for track in &project.tracks {
                                    ui.push_id(track.id, |ui| {
                                        self.channel_strip(ui, track, meter_height)
                                    });
                                }
                                if project.tracks.is_empty() {
                                    ui.label("Add a track to start mixing.");
                                }
                            });
                        });
                },
            );
            egui::Frame::new()
                .fill(Color32::from_rgb(28, 44, 44))
                .inner_margin(8)
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.set_width(82.0);
                    let peak = self.playback.meter(None);
                    ui.vertical_centered(|ui| {
                        ui.strong("Main");
                        ui.small("Stereo output");
                        ui.add_space(46.0);
                        ui.separator();
                        stereo_meter(ui, peak, meter_height);
                        ui.monospace(db_label(peak[0].max(peak[1])));
                    });
                });
        });
    }

    fn channel_strip(&mut self, ui: &mut egui::Ui, track: &Track, meter_height: f32) {
        let selected = self.selection.is_some_and(|(id, _)| id == track.id);
        let color = track_color(track);
        egui::Frame::new()
            .fill(track_background(color, selected))
            .stroke(Stroke::new(
                1.0_f32,
                if selected {
                    color
                } else {
                    Color32::from_gray(62)
                },
            ))
            .inner_margin(7)
            .corner_radius(6)
            .show(ui, |ui| {
                ui.set_width(93.0);
                ui.vertical_centered(|ui| {
                    let title =
                        egui::Button::new(egui::RichText::new(&track.name).color(color).strong())
                            .frame(false)
                            .truncate();
                    if ui
                        .add_sized([92.0, 20.0], title)
                        .on_hover_text(&track.name)
                        .clicked()
                    {
                        self.select(track, None);
                    }
                    ui.small(instrument_name(track.instrument));
                    let mut pan = track.pan;
                    ui.spacing_mut().slider_width = 43.0;
                    ui.horizontal(|ui| {
                        ui.small("Pan");
                        if ui
                            .add(egui::Slider::new(&mut pan, -1.0..=1.0).show_value(false))
                            .on_hover_text(format!("{:+.0}%", track.pan * 100.0))
                            .changed()
                        {
                            self.execute("set_track", json!({"track_id":track.id,"pan":pan}));
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.selectable_label(track.mute, "Mute").clicked() {
                            self.execute(
                                "set_track",
                                json!({"track_id":track.id,"mute":!track.mute}),
                            );
                        }
                        if ui.selectable_label(track.solo, "Solo").clicked() {
                            self.execute(
                                "set_track",
                                json!({"track_id":track.id,"solo":!track.solo}),
                            );
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().slider_width = meter_height;
                        let max_db = gain_db(1.5);
                        let mut db = gain_db(track.gain).max(-60.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut db, -60.0..=max_db)
                                    .vertical()
                                    .show_value(false),
                            )
                            .on_hover_text("Channel gain")
                            .changed()
                        {
                            let gain = if db <= -60.0 {
                                0.0
                            } else {
                                10.0_f32.powf(db / 20.0).min(1.5)
                            };
                            self.execute("set_track", json!({"track_id":track.id,"gain":gain}));
                        }
                        stereo_meter(ui, self.playback.meter(Some(track.id)), meter_height);
                    });
                    ui.monospace(db_label(track.gain));
                });
            });
    }

    fn editor(&mut self, ctx: &egui::Context, frame: &View) {
        egui::TopBottomPanel::bottom("editor")
            .resizable(true)
            .default_height(248.0)
            .min_height(220.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(!self.mixer, "Note editor").clicked() {
                        self.mixer = false;
                    }
                    if ui.selectable_label(self.mixer, "Mixer").clicked() {
                        self.mixer = true;
                    }
                });
                ui.separator();
                if self.mixer {
                    self.mixer_console(ui, &frame.project);
                } else if let Some((track, Some(clip))) = self.selected(&frame.project) {
                    if track.instrument != Instrument::Audio {
                        self.piano(ui, clip, frame.revision);
                        return;
                    }
                    ui.label("Edit audio clip settings in the inspector.");
                } else {
                    ui.label("Select an instrument clip to edit its notes.");
                }
            });
    }

    fn piano(&mut self, ui: &mut egui::Ui, clip: &Clip, revision: u64) {
        let mut notes = clip.notes.clone();
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(&clip.name);
            ui.separator();
            ui.add(
                egui::DragValue::new(&mut self.grid_pitch)
                    .range(0..=127)
                    .prefix("Top note "),
            );
            if let Some(index) = self.note.filter(|&index| index < notes.len()) {
                let note = &mut notes[index];
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut note.length)
                            .speed(0.05)
                            .range(0.01..=(clip.length - note.start).max(0.01))
                            .prefix("Length "),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut note.velocity)
                            .speed(0.02)
                            .range(0.0..=1.0)
                            .prefix("Velocity "),
                    )
                    .changed();
                if ui.button("Delete note").clicked() {
                    notes.remove(index);
                    self.note = None;
                    changed = true;
                }
            } else {
                ui.add(
                    egui::DragValue::new(&mut self.note_length)
                        .speed(0.25)
                        .range(0.01..=clip.length.max(0.01))
                        .prefix("Length "),
                );
            }
        });
        let beat_width = 56.0;
        let key_width = 54.0;
        let row_height = 18.0;
        const PITCH_ROWS: usize = 25;
        let top = self.grid_pitch.clamp(24, 127);
        egui::ScrollArea::both()
            .id_salt(("piano", clip.id))
            .show(ui, |ui| {
                let (area, _) = ui.allocate_exact_size(
                    vec2(
                        key_width + clip.length as f32 * beat_width,
                        PITCH_ROWS as f32 * row_height,
                    ),
                    Sense::hover(),
                );
                let left = area.left() + key_width;
                let painter = ui.painter_at(area);
                for row in 0..PITCH_ROWS {
                    let pitch = top - row as u8;
                    let y = area.top() + row as f32 * row_height;
                    let row_rect = Rect::from_min_size(
                        pos2(area.left(), y),
                        vec2(area.width(), row_height - 1.0),
                    );
                    let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
                    let shade = if black { 27 } else { 41 };
                    painter.rect_filled(row_rect, 0, Color32::from_gray(shade));
                    painter.rect_filled(
                        Rect::from_min_size(row_rect.min, vec2(key_width - 1.0, row_rect.height())),
                        0,
                        Color32::from_gray(shade + 24),
                    );
                    painter.text(
                        row_rect.left_center() + vec2(5.0, 0.0),
                        Align2::LEFT_CENTER,
                        pitch_name(pitch),
                        FontId::monospace(11.0),
                        Color32::WHITE,
                    );
                    let lane = Rect::from_min_max(pos2(left, y), row_rect.max);
                    let hit = ui.interact(lane, ui.id().with(("pitch", pitch)), Sense::click());
                    if hit.clicked() {
                        if let Some(pointer) = hit.interact_pointer_pos() {
                            let start = ((pointer.x - left) as f64 / beat_width as f64 / BEAT_GRID)
                                .floor()
                                * BEAT_GRID;
                            if start >= 0.0 && start <= clip.length - 0.01 {
                                notes.push(crate::project::Note {
                                    pitch,
                                    start,
                                    length: self.note_length.min(clip.length - start),
                                    velocity: 0.8,
                                });
                                self.note = Some(notes.len() - 1);
                                changed = true;
                            }
                        }
                    }
                }
                for step in 0..=(clip.length / BEAT_GRID).floor() as usize {
                    let x = left + step as f32 * beat_width * BEAT_GRID as f32;
                    painter.line_segment(
                        [pos2(x, area.top()), pos2(x, area.bottom())],
                        Stroke::new(
                            1.0_f32,
                            Color32::from_gray(if step % 4 == 0 { 74 } else { 50 }),
                        ),
                    );
                }
                let mut remove = None;
                for (index, note) in notes.iter().enumerate() {
                    if note.pitch > top || top - note.pitch >= PITCH_ROWS as u8 {
                        continue;
                    }
                    let rect = Rect::from_min_size(
                        pos2(
                            left + note.start as f32 * beat_width,
                            area.top() + (top - note.pitch) as f32 * row_height + 2.0,
                        ),
                        vec2(
                            (note.length as f32 * beat_width - 1.0).max(3.0),
                            row_height - 4.0,
                        ),
                    );
                    let hit = ui.interact(rect, ui.id().with(("note", index)), Sense::click());
                    if hit.clicked() {
                        self.note = Some(index);
                    }
                    if hit.secondary_clicked() {
                        remove = Some(index);
                    }
                    painter.rect_filled(
                        rect,
                        3,
                        if self.note == Some(index) {
                            ACCENT
                        } else {
                            COLORS[0]
                        },
                    );
                }
                if let Some(index) = remove {
                    notes.remove(index);
                    self.note = None;
                    changed = true;
                }
            });
        if changed {
            self.execute(
                "set_notes",
                json!({"clip_id":clip.id,"notes":notes,"expected_revision":revision}),
            );
        }
    }
}

struct View {
    project: Project,
    revision: u64,
    transport: Transport,
    undo: bool,
    redo: bool,
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let frame = {
            let session = self.state.session();
            View {
                project: session.project.clone(),
                revision: session.revision(),
                transport: session.transport.clone(),
                undo: session.can_undo(),
                redo: session.can_redo(),
            }
        };
        match self
            .playback
            .update(&frame.project, frame.revision, &frame.transport)
        {
            Ok(true) => {
                self.execute("transport", json!({"playing":false,"beat":0.0}));
            }
            Err(error) => {
                self.execute(
                    "transport",
                    json!({"playing":false,"beat":self.playback.beat()}),
                );
                self.error = true;
                self.status = format!("Audio output · {error}");
            }
            Ok(false) => {}
        }

        if !ctx.wants_keyboard_input() {
            let (play, redo, undo) = ctx.input_mut(|input| {
                (
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Space),
                    input.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::Z,
                    ),
                    input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z),
                )
            });
            if play {
                self.toggle_play(&frame.transport);
            }
            if undo {
                self.execute("undo", json!({}));
            }
            if redo {
                self.execute("redo", json!({}));
            }
        }
        self.toolbar(ctx, &frame);
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    if self.error {
                        Color32::LIGHT_RED
                    } else {
                        ACCENT
                    },
                    &self.status,
                );
                ui.separator();
                ui.label(&self.connection);
            });
        });
        self.inspector(ctx, &frame);
        self.editor(ctx, &frame);
        egui::CentralPanel::default().show(ctx, |ui| self.arrangement(ui, &frame.project));
        ctx.request_repaint_after(Duration::from_millis(if frame.transport.playing {
            16
        } else {
            100
        }));
    }
}

fn id_from(value: &Value, key: &str) -> Option<u32> {
    u32::try_from(value[key].as_u64()?).ok()
}

fn gain_db(gain: f32) -> f32 {
    20.0 * gain.log10()
}

fn db_label(gain: f32) -> String {
    if gain <= 0.001 {
        "−∞ dB".into()
    } else {
        format!("{:+.1} dB", gain_db(gain))
    }
}

fn stereo_meter(ui: &mut egui::Ui, peak: [f32; 2], height: f32) {
    let (body, response) = ui.allocate_exact_size(vec2(53.0, height), Sense::hover());
    response.on_hover_text(format!(
        "L: {}  R: {}",
        db_label(peak[0]),
        db_label(peak[1])
    ));
    let painter = ui.painter_at(body);
    let level_y = |db: f32| body.bottom() - ((db + 60.0) / 60.0).clamp(0.0, 1.0) * height;
    for (index, value) in peak.into_iter().enumerate() {
        let x = body.left() + index as f32 * 9.0;
        let bar = Rect::from_min_size(pos2(x, body.top()), vec2(6.0, height));
        painter.rect_filled(bar, 2, Color32::from_rgb(14, 18, 24));
        let db = gain_db(value);
        for (lower, upper, color) in [
            (-60.0, -12.0, ACCENT),
            (-12.0, -3.0, Color32::from_rgb(229, 188, 106)),
            (-3.0, 0.0, Color32::from_rgb(245, 118, 101)),
        ] {
            if db > lower {
                let area = Rect::from_min_max(
                    pos2(x, level_y(db.min(upper))),
                    pos2(bar.right(), level_y(lower)),
                );
                painter.rect_filled(area, 1, color);
            }
        }
    }
    for tick in [0, -12, -24, -48, -60] {
        let y = level_y(tick as f32).clamp(body.top() + 5.0, body.bottom() - 5.0);
        painter.text(
            pos2(body.left() + 21.0, y),
            Align2::LEFT_CENTER,
            tick.to_string(),
            FontId::monospace(9.0),
            Color32::LIGHT_GRAY,
        );
    }
}

fn snap(beat: f64) -> f64 {
    ((beat / BEAT_GRID).round() * BEAT_GRID).clamp(0.0, 720.0)
}

fn track_color(track: &Track) -> Color32 {
    COLORS[track.id as usize % COLORS.len()]
}

fn track_background(accent: Color32, selected: bool) -> Color32 {
    Color32::from_rgb(24, 28, 37).lerp_to_gamma(accent, if selected { 0.30 } else { 0.18 })
}

fn instrument_name(instrument: Instrument) -> &'static str {
    match instrument {
        Instrument::Sine => "Sine",
        Instrument::Triangle => "Triangle",
        Instrument::Square => "Square",
        Instrument::Audio => "WAV audio",
    }
}

fn pitch_name(pitch: u8) -> String {
    let names = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{}{}",
        names[pitch as usize % 12],
        i16::from(pitch / 12) - 1
    )
}

fn read_file(path: &std::path::Path, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buffer = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    if buffer.len() as u64 > limit {
        return Err("The file exceeds the size limit.".into());
    }
    Ok(buffer)
}
