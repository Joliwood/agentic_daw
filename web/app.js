'use strict';

const $ = id => document.getElementById(id);
const colors = ['#89c9e6', '#b19afa', '#f4b57f', '#84d8ad', '#e899b6', '#d4d981'];
const instruments = { sine: 'Sinus', triangle: 'Triangle', square: 'Carré', audio: 'Audio WAV' };
const session = { state: null, track: null, clip: null, note: null, tab: 'notes', beatWidth: 48 };
const transport = { context: null, node: null, job: 0, pending: null, cache: null };
const piano = { clip: null, step: 0.25, length: 0.5 };
let drag = null;
let importPosition = null;

const escape = value => String(value).replace(/[&<>"']/g, c =>
  ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const round = value => Math.round(value * 1000) / 1000;
const project = () => session.state.project;
const currentTrack = () => project().tracks.find(track => track.id === session.track);
const currentClip = () => currentTrack()?.clips.find(clip => clip.id === session.clip);
const color = track => colors[(track.id - 1) % colors.length];
const editable = element => element.matches('input, select, textarea, [contenteditable="true"]');

function status(message, error = false) {
  $('status').textContent = message;
  $('status').classList.toggle('error', error);
}

async function request(path, options) {
  const response = await fetch(path, options);
  if (!response.ok) {
    const body = await response.json().catch(() => ({}));
    const error = new Error(body.error || `Erreur du moteur (${response.status}).`);
    error.status = response.status;
    throw error;
  }
  return response;
}

function applyState(state, force = false) {
  const restarted = session.state && session.state.instance !== state.instance;
  if (restarted) {
    session.state = null;
    session.track = session.clip = session.note = null;
    transport.cache = null;
  }
  const old = session.state;
  if (old && (old.revision > state.revision || old.transport.sequence > state.transport.sequence)) return;
  const changed = !old || old.revision !== state.revision;
  const moved = !old || old.transport.sequence !== state.transport.sequence;
  const seek = !old || old.transport.seek !== state.transport.seek;
  const beat = seek ? state.transport.beat : playPosition();
  session.state = state;
  if (changed || force) render();
  if (changed || moved) syncTransport(beat);
}

async function action(name, args = {}, selectCreated = null) {
  try {
    const response = await request('/api/action', {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ action: name, args }),
    });
    const state = await response.json();
    if (selectCreated === 'track') {
      session.track = state.createdId;
      session.clip = null;
      session.note = null;
    }
    if (selectCreated === 'clip') {
      session.track = state.createdTrackId;
      session.clip = state.createdId;
      session.note = null;
    }
    applyState(state, Boolean(selectCreated));
    if (name !== 'transport') status('Projet synchronisé');
    return state;
  } catch (error) {
    status(error.message, true);
    return null;
  }
}

async function refresh() {
  try {
    const wasOffline = $('connection').classList.contains('offline');
    const state = await (await request('/api/state')).json();
    const first = session.state === null;
    applyState(state);
    $('connection').classList.remove('offline');
    if (first || wasOffline) status('Projet synchronisé');
  } catch {
    $('connection').classList.add('offline');
    status('Moteur indisponible', true);
  }
  setTimeout(refresh, 450);
}

function select(track, clip = null) {
  session.track = track;
  session.clip = clip;
  session.note = null;
  for (const header of $('timeline').querySelectorAll('[data-track] .track-header')) {
    header.classList.toggle('selected', Number(header.parentElement.dataset.track) === track);
  }
  for (const button of $('timeline').querySelectorAll('[data-clip]')) {
    button.classList.toggle('selected', Number(button.dataset.clip) === clip);
  }
  renderInspector();
  renderEditor();
}

function render() {
  const track = currentTrack();
  if (!track) session.track = session.clip = session.note = null;
  if (!currentClip()) session.clip = session.note = null;
  if (!currentClip()?.notes[session.note]) session.note = null;
  if (document.activeElement !== $('title')) $('title').value = project().title;
  if (document.activeElement !== $('bpm')) $('bpm').value = project().bpm;
  $('undo').disabled = !session.state.canUndo;
  $('redo').disabled = !session.state.canRedo;
  renderTimeline();
  renderInspector();
  renderEditor();
  paintTransport();
}

function renderTimeline() {
  const { tracks, beats } = project();
  const width = session.beatWidth;
  const bars = Math.max(12, Math.ceil(beats / 4) + 2);
  const ruler = Array.from({ length: bars }, (_, index) =>
    `<span class="measure" style="left:${index * width * 4}px">${index + 1}</span>`).join('');
  const rows = tracks.map(track => {
    const clips = track.clips.map(clip => {
      const minPitch = Math.min(...clip.notes.map(note => note.pitch), 60);
      const maxPitch = Math.max(...clip.notes.map(note => note.pitch), 72);
      const markers = track.instrument === 'audio' ? '<span class="audio-label">WAV</span>' :
        clip.notes.map(note => `<span class="mini-note" style="left:${note.start / clip.length * 100}%;width:${note.length / clip.length * 100}%;bottom:${5 + (note.pitch - minPitch) / (maxPitch - minPitch) * 23}px"></span>`).join('');
      return `<button class="clip ${clip.id === session.clip ? 'selected' : ''}" draggable="true"
          data-clip="${clip.id}" title="${escape(clip.name)}" aria-label="${escape(clip.name)}, temps ${clip.start + 1}"
          style="left:${clip.start * width}px;width:${Math.max(4, clip.length * width - 2)}px">
          <strong>${escape(clip.name)}</strong>${markers}</button>`;
    }).join('');
    return `<div class="timeline-row" data-track="${track.id}" style="--track-color:${color(track)}">
      <div class="track-header ${session.track === track.id ? 'selected' : ''}">
        <button class="name" data-select="${track.id}" title="${escape(track.name)}">${escape(track.name)}</button>
        ${toggle('mute', track)}${toggle('solo', track)}
      </div>
      <div class="lane">${clips}</div>
    </div>`;
  }).join('');
  const empty = '<p class="empty">Ajoutez une piste ou ouvrez le projet de démonstration.</p>';
  $('timeline').innerHTML = `<div class="grid" style="--beat:${width}px;--bar:${width * 4}px;--content-width:${bars * width * 4}px">
    <div class="timeline-row ruler"><div class="track-header">Pistes</div><div class="lane">${ruler}</div></div>
    ${rows || empty}<div id="playhead" class="playhead"></div>
  </div>`;
}

function toggle(field, track) {
  const label = field === 'mute' ? 'Couper le son' : 'Solo';
  return `<button class="toggle" data-toggle="${field}" data-id="${track.id}" aria-pressed="${track[field]}"
    aria-label="${label} · ${escape(track.name)}" title="${label}">${field[0].toUpperCase()}</button>`;
}

function field(label, fieldName, value, options = '') {
  return `<label class="field"><span>${label}</span><input data-field="${fieldName}" value="${escape(value)}" ${options}></label>`;
}

function renderInspector() {
  const track = currentTrack();
  const clip = currentClip();
  if (!track) {
    $('inspector-content').innerHTML = '<p class="empty">Sélectionnez une piste ou un clip.</p>';
    return;
  }
  const instrumentOptions = Object.entries(instruments)
    .filter(([key]) => (track.instrument === 'audio') === (key === 'audio'))
    .map(([key, label]) => `<option value="${key}" ${key === track.instrument ? 'selected' : ''}>${label}</option>`).join('');
  const clipFields = clip ? `<hr><h3>Clip</h3>
    ${field('Nom', 'clip-name', clip.name, 'maxlength="80"')}
    ${field('Début', 'start', clip.start + 1, 'type="number" min="1" step="0.25"')}
    ${field('Durée', 'length', round(clip.length), 'type="number" min="0.01" step="0.01"')}
    <div class="actions"><button data-command="duplicate_clip">Dupliquer</button>
    <button class="danger" data-command="remove_clip">Supprimer le clip</button></div>` : '';
  $('inspector-content').innerHTML = `<h3>Piste</h3>
    ${field('Nom', 'track-name', track.name, 'maxlength="80"')}
    <label class="field"><span>Source</span><select data-field="instrument">${instrumentOptions}</select></label>
    ${mixFields(track)}
    <div class="actions">${toggle('mute', track)}${toggle('solo', track)}
      ${track.instrument !== 'audio' ? '<button data-command="add_clip">+ Clip</button>' : ''}
      <button class="danger" data-command="remove_track">Supprimer la piste</button>
    </div>${clipFields}`;
}

function mixFields(track) {
  return field('Volume', 'gain', track.gain, `type="range" min="0" max="1.5" step="0.01" data-id="${track.id}"`) +
    field('Pan', 'pan', track.pan, `type="range" min="-1" max="1" step="0.01" data-id="${track.id}"`);
}

function renderEditor() {
  $('notes-tab').setAttribute('aria-pressed', session.tab === 'notes');
  $('mixer-tab').setAttribute('aria-pressed', session.tab === 'mixer');
  const clip = currentClip();
  const editor = $('editor');
  $('editor-tools').replaceChildren();
  if (session.tab === 'mixer') {
    piano.clip = null;
    editor.innerHTML = project().tracks.length === 0 ? '<p class="empty">Ajoutez une piste pour commencer le mixage.</p>' :
      `<div class="mixer">${project().tracks.map(track => `<article class="channel" style="--track-color:${color(track)}">
        <h3>${escape(track.name)}</h3>${mixFields(track)}<div class="actions">${toggle('mute', track)}${toggle('solo', track)}</div>
      </article>`).join('')}</div>`;
    return;
  }
  if (!clip || currentTrack().instrument === 'audio') {
    piano.clip = null;
    editor.innerHTML = '<p class="empty">Sélectionnez un clip instrument. Double-cliquez sur une piste instrument pour créer un clip.</p>';
    return;
  }
  const selected = clip.notes[session.note];
  $('editor-tools').innerHTML = `<label>Grille <select id="note-step" aria-label="Division de la grille">
      ${[0.25, 0.5, 1].map(n => `<option value="${n}" ${n === piano.step ? 'selected' : ''}>${n}</option>`).join('')}
    </select></label><label>Durée <input id="note-length" type="number" value="${selected?.length ?? piano.length}"
        min="0.01" max="${clip.length}" step="any" style="width:60px"></label>
    ${selected ? `<label>Vél. <input id="velocity" type="number" value="${selected.velocity}" min="0" max="1" step="0.05" style="width:60px"></label>
      <button id="delete-note">Supprimer</button>` : ''}`;
  const scroll = editor.scrollTop;
  const scrollLeft = editor.scrollLeft;
  const names = ['Do', 'Do♯', 'Ré', 'Ré♯', 'Mi', 'Fa', 'Fa♯', 'Sol', 'Sol♯', 'La', 'La♯', 'Si'];
  const notesByPitch = new Map();
  clip.notes.forEach((note, i) => {
    const group = notesByPitch.get(note.pitch) ?? [];
    group.push({ note, i });
    notesByPitch.set(note.pitch, group);
  });
  const rows = Array.from({ length: 128 }, (_, i) => {
    const pitch = 127 - i;
    const label = names[pitch % 12] + (Math.floor(pitch / 12) - 1);
    const notes = (notesByPitch.get(pitch) ?? []).map(({ note, i }) =>
      `<button class="note ${i === session.note ? 'selected' : ''}" data-note="${i}"
        title="${label} · ${round(note.start + 1)}"
        style="left:${note.start * 48}px;width:${Math.max(4, note.length * 48 - 1)}px"></button>`).join('');
    return `<div class="piano-row ${label.includes('♯') ? 'black' : 'white'}">
      <span class="key">${label}</span><div class="piano-notes" data-pitch="${pitch}"
      style="min-width:${clip.length * 48}px;background-size:48px 100%, ${piano.step * 48}px 100%">${notes}</div></div>`;
  }).join('');
  editor.innerHTML = `<div class="piano-grid">${rows}</div>`;
  const topPitch = Math.max(60, ...clip.notes.map(note => note.pitch));
  editor.scrollTop = piano.clip === clip.id ? scroll : Math.max(0, 127 - topPitch - 4) * 19;
  editor.scrollLeft = piano.clip === clip.id ? scrollLeft : 0;
  piano.clip = clip.id;
}

function playPosition() {
  if (!transport.node) return transport.pending ?? session.state?.transport.beat ?? 0;
  const playing = transport.node;
  const elapsed = (transport.context.currentTime - playing.time) * playing.bpm / 60;
  const beat = playing.beat + elapsed;
  return playing.source.loop ? beat % playing.beats : Math.min(beat, playing.beats);
}

function clearSource() {
  if (!transport.node) return;
  transport.node.source.onended = null;
  transport.node.source.stop();
  transport.node.source.disconnect();
  transport.node = null;
}

async function syncTransport(beat) {
  const job = ++transport.job;
  const { playing, looping } = session.state.transport;
  const revision = session.state.revision;
  const { bpm, beats } = project();
  transport.pending = beat;
  if (!playing) {
    clearSource();
    return;
  }
  if (transport.context?.state !== 'running') {
    status('Cliquez sur Lecture pour activer le son.');
    return;
  }
  try {
    let buffer = transport.cache?.revision === revision ? transport.cache.buffer : null;
    if (!buffer) {
      const response = await request(`/api/render.wav?revision=${revision}`);
      buffer = await transport.context.decodeAudioData(await response.arrayBuffer());
    }
    if (job !== transport.job) return;
    transport.cache = { revision, buffer };
    if (transport.node && transport.node.sequence === session.state.transport.sequence) beat = playPosition();
    clearSource();
    if (beat >= beats) beat = 0;
    const source = transport.context.createBufferSource();
    source.buffer = buffer;
    source.loop = looping;
    source.connect(transport.context.destination);
    transport.node = { source, beat, bpm, beats, time: transport.context.currentTime, sequence: session.state.transport.sequence };
    source.onended = () => {
      if (transport.node?.source !== source) return;
      transport.node = null;
      source.disconnect();
      void action('transport', { playing: false, beat: 0 });
    };
    source.start(0, Math.min(beat * 60 / bpm, buffer.duration - 0.001));
  } catch (error) {
    if (job !== transport.job) return;
    if (error.status === 409) return; // The next state poll will request the newer mix.
    clearSource();
    await action('transport', { playing: false, beat });
    status(error.message, true);
  }
}

function paintTransport() {
  if (!session.state) return;
  const beat = playPosition();
  const whole = Math.floor(beat);
  const position = `${String(Math.floor(whole / 4) + 1).padStart(3, '0')}.${whole % 4 + 1}.${String(Math.floor((beat % 1) * 100)).padStart(2, '0')}`;
  if ($('position').value !== position) $('position').value = position;
  if ($('playhead')) $('playhead').style.left = `calc(var(--header-width) + ${beat * session.beatWidth}px)`;
  const active = session.state.transport.playing && transport.context?.state === 'running';
  $('play').setAttribute('aria-pressed', Boolean(active));
  $('play').textContent = active ? 'Ⅱ' : '▶';
  $('loop').setAttribute('aria-pressed', session.state.transport.looping);
}

async function playPause() {
  if (!session.state) return;
  try {
    const running = transport.context?.state === 'running';
    if (running && session.state.transport.playing) {
      return await action('transport', { playing: false, beat: playPosition() });
    }
    transport.context ??= new AudioContext();
    await transport.context.resume();
    return await action('transport', { playing: true, beat: playPosition() });
  } catch (error) {
    status(error.message, true);
  }
}

function addClip(trackId, start) {
  return action('add_clip', { track_id: trackId, name: 'Nouveau clip', start, length: 4 }, 'clip');
}

function laneBeat(event, lane) {
  return Math.max(0, (event.clientX - lane.getBoundingClientRect().left) / session.beatWidth);
}

function handleToggle(event) {
  const target = event.target.closest('[data-toggle]');
  if (!target) return false;
  const track = project().tracks.find(t => t.id === Number(target.dataset.id));
  const field = target.dataset.toggle;
  if (track) void action('set_track', { track_id: track.id, [field]: !track[field] });
  return true;
}

$('timeline').addEventListener('click', event => {
  if (!session.state || handleToggle(event)) return;
  const track = event.target.closest('[data-track]');
  const clip = event.target.closest('[data-clip]');
  if (track) select(Number(track.dataset.track), clip ? Number(clip.dataset.clip) : null);
  const ruler = event.target.closest('.ruler .lane');
  if (ruler) void action('transport', { beat: Math.floor(laneBeat(event, ruler) * 4) / 4 });
});

$('timeline').addEventListener('dblclick', event => {
  const lane = event.target.closest('[data-track] .lane');
  if (!lane || event.target.closest('[data-clip]')) return;
  const track = project().tracks.find(t => t.id === Number(lane.parentElement.dataset.track));
  if (!track) return;
  const start = Math.floor(laneBeat(event, lane) * 4) / 4;
  if (track.instrument !== 'audio') void addClip(track.id, start);
  else pickAudio(track.id, start);
});

$('timeline').addEventListener('dragstart', event => {
  const clip = event.target.closest('[data-clip]');
  if (!clip) return;
  const parent = clip.closest('[data-track]');
  drag = { id: Number(clip.dataset.clip), track: Number(parent.dataset.track),
    offset: (event.clientX - clip.getBoundingClientRect().left) / session.beatWidth };
  event.dataTransfer.setData('text/plain', String(drag.id));
  event.dataTransfer.effectAllowed = 'move';
});
$('timeline').addEventListener('dragover', event => {
  if (drag && event.target.closest('[data-track] .lane')) event.preventDefault();
});
$('timeline').addEventListener('dragend', () => { drag = null; });
$('timeline').addEventListener('drop', async event => {
  const lane = event.target.closest('[data-track] .lane');
  if (!drag || !lane) return;
  event.preventDefault();
  const track = Number(lane.parentElement.dataset.track);
  const id = drag.id;
  const start = Math.max(0, Math.round((laneBeat(event, lane) - drag.offset) * 4) / 4);
  if (await action('set_clip', { clip_id: id, track_id: track, start })) select(track, id);
});

$('inspector-content').addEventListener('click', event => {
  if (handleToggle(event)) return;
  const command = event.target.dataset.command;
  const track = currentTrack();
  if (!command || !track) return;
  if (command === 'add_clip') void addClip(track.id, Math.floor(playPosition()));
  else if (command === 'remove_track') void action(command, { track_id: track.id });
  else if (currentClip()) void action(command, { clip_id: session.clip }, command === 'duplicate_clip' ? 'clip' : null);
});

function mixChange(event) {
  const field = event.target.dataset.field;
  if (field !== 'gain' && field !== 'pan') return false;
  void action('set_track', { track_id: Number(event.target.dataset.id), [field]: Number(event.target.value) });
  return true;
}

$('inspector-content').addEventListener('change', event => {
  if (mixChange(event)) return;
  const field = event.target.dataset.field;
  const value = event.target.value;
  if (field === 'track-name' || field === 'instrument') {
    void action('set_track', { track_id: session.track, [field === 'track-name' ? 'name' : field]: value });
  } else if (currentClip()) {
    const fields = { 'clip-name': { name: value }, start: { start: Number(value) - 1 }, length: { length: Number(value) } };
    if (fields[field]) void action('set_clip', { clip_id: session.clip, ...fields[field] });
  }
});
$('editor').addEventListener('change', mixChange);

function editNotes(notes, selected) {
  if (!currentClip()) return;
  session.note = selected;
  return action('set_notes', { clip_id: session.clip, notes, expected_revision: session.state.revision });
}

$('editor').addEventListener('click', event => {
  if (!session.state || handleToggle(event)) return;
  const clip = currentClip();
  const note = event.target.closest('[data-note]');
  if (note) {
    session.note = Number(note.dataset.note);
    renderEditor();
    return;
  }
  const row = event.target.closest('[data-pitch]');
  if (!row || !clip) return;
  const step = piano.step;
  const start = Math.floor((event.clientX - row.getBoundingClientRect().left) / (48 * step)) * step;
  if (start < 0 || start >= clip.length - 0.01) return;
  const pitch = Number(row.dataset.pitch);
  const length = Math.min(piano.length, clip.length - start);
  void editNotes([...clip.notes, { pitch, start, length, velocity: 0.8 }], clip.notes.length);
});

function removeNote(index) {
  const clip = currentClip();
  if (clip?.notes[index]) void editNotes(clip.notes.filter((_, i) => i !== index), null);
}

$('editor').addEventListener('contextmenu', event => {
  const note = event.target.closest('[data-note]');
  if (!note) return;
  event.preventDefault();
  removeNote(Number(note.dataset.note));
});
$('editor-tools').addEventListener('click', event => {
  if (event.target.id === 'delete-note') removeNote(session.note);
});
$('editor-tools').addEventListener('change', event => {
  const value = Number(event.target.value);
  const clip = currentClip();
  const index = session.note;
  if (event.target.id === 'note-step') {
    piano.step = value;
    renderEditor();
  } else if (event.target.id === 'note-length' || event.target.id === 'velocity') {
    if (!event.target.checkValidity()) return;
    if (clip?.notes[index]) {
      const field = event.target.id === 'velocity' ? 'velocity' : 'length';
      const next = clip.notes.map((note, i) => i === index ? { ...note, [field]: value } : note);
      void editNotes(next, index);
    } else if (event.target.id === 'note-length') piano.length = value;
  }
});

$('title').addEventListener('change', () => void action('set_project', { title: $('title').value }));
$('bpm').addEventListener('change', () => void action('set_project', { bpm: Number($('bpm').value) }));
$('zoom').addEventListener('input', () => {
  session.beatWidth = Number($('zoom').value);
  if (session.state) { renderTimeline(); paintTransport(); }
});
$('notes-tab').onclick = () => { session.tab = 'notes'; if (session.state) renderEditor(); };
$('mixer-tab').onclick = () => { session.tab = 'mixer'; if (session.state) renderEditor(); };
$('play').onclick = playPause;
$('stop').onclick = () => action('transport', { playing: false, beat: 0 });
$('rewind').onclick = () => action('transport', { beat: 0 });
$('loop').onclick = () => session.state && action('transport', { looping: !session.state.transport.looping, beat: playPosition() });
$('undo').onclick = () => action('undo');
$('redo').onclick = () => action('redo');
$('new').onclick = () => action('new_project');
$('demo').onclick = () => action('load_demo');
$('add-track').onclick = () => action('add_track', { name: 'Instrument', instrument: 'triangle' }, 'track');
$('add-audio').onclick = () => action('add_track', { name: 'Audio', instrument: 'audio' }, 'track');
$('open').onclick = () => $('project-file').click();
$('import').onclick = () => {
  if (session.state) pickAudio(currentTrack()?.instrument === 'audio' ? session.track : undefined, round(playPosition()));
};

function pickAudio(track_id, start) {
  importPosition = { track_id, start };
  $('audio-file').click();
}

$('project-file').onchange = async event => {
  const [file] = event.target.files;
  event.target.value = '';
  if (!file) return;
  try {
    if (file.size > 45 * 1024 * 1024) throw new Error('Le fichier projet dépasse 45 Mio.');
    const data = JSON.parse(await file.text());
    if (data.format !== 1) throw new Error('Format de projet incompatible.');
    await action('open_project', { project: data.project });
  } catch (error) { status(error.message, true); }
};

$('audio-file').onchange = async event => {
  const [file] = event.target.files;
  event.target.value = '';
  const position = importPosition;
  importPosition = null;
  if (!file || !position) return;
  try {
    if (file.size > 30 * 1024 * 1024) throw new Error('Le WAV dépasse 30 Mio.');
    const url = await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.onerror = () => reject(new Error('Lecture du fichier WAV impossible.'));
      reader.readAsDataURL(file);
    });
    await action('import_wav', { ...position, name: Array.from(file.name).slice(0, 80).join(''),
      wav: url.slice(url.indexOf(',') + 1) }, 'clip');
  } catch (error) { status(error.message, true); }
};

$('export').onclick = async () => {
  if (!session.state) return;
  const button = $('export');
  button.disabled = true;
  try {
    status('Rendu WAV en cours…');
    const response = await request(`/api/render.wav?download=true&revision=${session.state.revision}`);
    const url = URL.createObjectURL(await response.blob());
    const link = document.createElement('a');
    link.href = url;
    link.download = 'mix.wav';
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 30_000);
    status('Export WAV prêt');
  } catch (error) { status(error.message, true); }
  finally { button.disabled = false; }
};

document.addEventListener('keydown', event => {
  if (!session.state || editable(event.target)) return;
  if (event.code === 'Space' && !event.target.matches('button, a')) {
    event.preventDefault();
    void playPause();
  } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z') {
    event.preventDefault();
    void action(event.shiftKey ? 'redo' : 'undo');
  } else if (event.key === 'Delete') {
    if (session.note !== null && session.tab === 'notes') removeNote(session.note);
    else if (session.clip !== null) void action('remove_clip', { clip_id: session.clip });
  }
});

function animate() {
  paintTransport();
  requestAnimationFrame(animate);
}
void refresh();
requestAnimationFrame(animate);
