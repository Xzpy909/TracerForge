import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { FileInfo, TrackInfo } from '../src/lib/api.ts';
import { type Pair, colorNote, colorOptions, missing } from '../src/lib/colors.ts';
import {
  actions,
  containerJob,
  countChanges,
  countLanguages,
  fitsMp4,
  isLanguage,
  keepLanguages,
  keptLanguages,
  languageNames,
  newContainer,
  newTrack,
  ruleFor,
  trackKey,
  trackNotes,
  withoutPairs,
} from '../src/lib/container.ts';
import { findOption, passes, wantedSize, withSize, withValue, words, zoneOptions } from '../src/lib/encoders.ts';
import { type Filter, finalSize, pictureFactor, script } from '../src/lib/filters.ts';
import { hdrJob, hdrRows } from '../src/lib/hdr.ts';
import { dropped, moved } from '../src/lib/moves.ts';
import { byName, splitNames } from '../src/lib/names.ts';
import { describe, firstTemplates } from '../src/lib/presets.ts';
import { addedFiles, restoreTracks } from '../src/lib/session.ts';
import { bitrateFor, restOf } from '../src/lib/size.ts';
import { filesOf, findResults, targetFor } from '../src/lib/targets.ts';
import { plain, styled } from '../src/lib/terminal.ts';
import { newTracers } from '../src/lib/tracers.ts';

const crop = { isOn: true, left: 0, top: 140, right: 0, bottom: 140 };
const size = { width: 1920, height: 1080 };
const filter = (name: string, values = {}): Filter => ({ id: 1, name, isOn: true, values });

test('writes scripts', () => {
  const filters = [filter('CAS', { sharpness: 0.7 }), filter('Spline36'), filter('SMDegrain')];
  const parts = { path: 'D:\\Moonforge.mkv', size, crop, filters, keep: [[0, 9]] as [number, number][], isTopFirst: null };
  assert.deepEqual(finalSize(size, crop, filters), { width: 1280, height: 534 });
  assert.equal(
    script(parts),
    `import vapoursynth as vs
import tracerforge as tf

core = vs.core

clip = core.tracer.Source(r"D:\\Moonforge.mkv")
clip = clip[0:10]
clip = core.std.Crop(clip, left=0, right=0, top=140, bottom=140)
clip = core.cas.CAS(clip, sharpness=0.7)
clip = core.resize.Spline36(clip, width=1280, height=534)
clip = tf.smdegrain(clip, thsad=300, tr=2)
clip.set_output()
`,
  );
  assert.match(script(parts, true), /Source\(.*\)\nclip\.set_output\(1\)\nclip = core\.std\.Crop/);
});

test('puts fields in order before anything else', () => {
  const parts = {
    path: 'D:\\Calypso.vob',
    size: { width: 720, height: 576 },
    crop: { isOn: true, left: 8, top: 2, right: 8, bottom: 2 },
    filters: [filter('SMDegrain'), filter('QTGMC', { sharpness: 0.5, grain: 0.4 })],
    keep: [[25, 49]] as [number, number][],
    isTopFirst: false,
  };
  const lines = (changes = {}) => script({ ...parts, ...changes }).split('\n').slice(6, 9);
  assert.deepEqual(lines(), [
    'clip = clip[25:50]',
    'clip = tf.qtgmc(clip, quality="normal", top_first=False, sharpness=0.5, grain=0.4)',
    'clip = core.std.Crop(clip, left=8, right=8, top=2, bottom=2)',
  ]);
  // Without knowing the order, the script asks the video.
  assert.doesNotMatch(lines({ isTopFirst: null })[1], /top_first/);
  // What somebody chose counts more, and matching leaves nothing to sharpen.
  const filters = [filter('QTGMC', { order: 1, match: 2, sharpness: 0.5, rate: 1 })];
  assert.equal(
    lines({ filters })[1],
    'clip = tf.qtgmc(clip, quality="normal", top_first=True, double=False, match=2)',
  );
  assert.equal(pictureFactor(parts.filters), 2);
  assert.equal(pictureFactor(filters), 1);
  assert.equal(pictureFactor([{ ...parts.filters[1], isOn: false }]), 1);
});

test('writes command lines', () => {
  assert.deepEqual(passes('av1', { grain: 10 }), [
    ['--quantizer', '100', '--speed', '2', '--grain', '10'],
  ]);
  assert.deepEqual(passes('av1', { mode: 1, bitrate: 1500, quant: 80 }), [
    ['--pass', '1', '--stats', 'passes.txt', '--bitrate', '1500', '--speed', '2'],
    ['--pass', '2', '--stats', 'passes.txt', '--bitrate', '1500', '--speed', '2'],
  ]);
  assert.deepEqual(passes('x265', {}), [['--crf', '20', '--output-depth', '10']]);
  // The tune brings its own values along, which need not be written.
  assert.deepEqual(passes('x264', { quant: 18, preset: 7, tune: 2 }), [
    ['--crf', '18', '--preset', 'slower', '--tune', 'animation', '--output-depth', '8'],
  ]);
  const two = passes('x264', { mode: 3, custom: '--opts "a b"' });
  assert.equal(two.length, 2);
  assert.deepEqual(two[1].slice(0, 6), ['--pass', '2', '--stats', 'passes.log', '--bitrate', '5000']);
  assert.deepEqual(two[1].slice(-2), ['--opts', 'a b']);
});

test('counts zones without the frames that are cut', () => {
  const zones = [
    { first: 0, last: 99, quality: 60 },
    { first: 150, last: 349, share: 150 },
    { first: 400, last: 450, quality: 160 },
  ];
  assert.deepEqual(zoneOptions(zones, []), ['--zones', '0,99,q=60/150,349,b=1.5/400,450,q=160']);
  // Frames 50 to 199 become 0 to 149, and 300 to 399 follow them.
  const keep: [number, number][] = [[50, 199], [300, 399]];
  assert.deepEqual(zoneOptions(zones, keep), ['--zones', '0,49,q=60/100,199,b=1.5']);
  assert.deepEqual(zoneOptions([], keep), []);
  // Each frame of the source becomes two.
  assert.deepEqual(zoneOptions(zones, keep, 2), ['--zones', '0,99,q=60/200,399,b=1.5']);
});

test('counts the languages of tracks', () => {
  const info = {
    index: 1,
    file: null,
    kind: 'subtitle' as const,
    codec: 'ASS',
    name: null,
    isDefault: false,
    isForced: false,
    canCopy: true,
    canConvert: false,
    fitsMp4: false,
    bytes: null,
    packets: null,
    marks: [],
    delay: 0,
  };
  const tracks = ['eng', 'hun', 'eng', null].map((language) => newTrack({ ...info, language }));
  tracks[0].isKept = false;
  assert.deepEqual(countLanguages(tracks), [
    { code: 'eng', all: 2, kept: 1 },
    { code: 'hun', all: 1, kept: 1 },
    { code: 'und', all: 1, kept: 1 },
  ]);
  assert.equal(newTrack({ ...info, language: null, canCopy: false }).isKept, false);

  const infos = ['jpn', 'eng', 'eng', 'hun'].map((language, i) => ({
    ...info,
    language,
    kind: i < 2 ? ('audio' as const) : ('subtitle' as const),
  }));
  const file = { tracks: infos } as unknown as FileInfo;
  const keep = (languages: Parameters<typeof keepLanguages>[2]) => {
    const tracks = infos.map(newTrack);
    keepLanguages(file, tracks, languages);
    return tracks.map(({ isKept }) => isKept);
  };
  assert.deepEqual(keep({}), [true, true, true, true]);
  assert.deepEqual(keep({ audio: ['jpn'], subtitle: ['hun'] }), [true, false, false, true]);
  // Nothing fits, but only sound is needed.
  assert.deepEqual(keep({ audio: ['fra'], subtitle: ['fra'] }), [true, true, false, false]);
  assert.deepEqual(keep({ audio: [] }), [false, false, true, true]);
  assert.deepEqual(keptLanguages(file, infos.map(newTrack), 'subtitle'), ['eng', 'hun']);

  const spare = (otherwise: 'first' | 'none') => {
    const tracks = infos.map(newTrack);
    keepLanguages(file, tracks, { audio: ['fra'] }, otherwise);
    return tracks.map(({ isKept }) => isKept);
  };
  assert.deepEqual(spare('first'), [true, false, true, true]);
  assert.deepEqual(spare('none'), [false, false, true, true]);
});

test('makes rules out of the tracks that are kept', () => {
  const track = (kind: string, language: string) => ({ kind, language, codec: 'AAC', canCopy: true });
  const infos = [track('audio', 'jpn'), track('audio', 'eng'), track('subtitle', 'eng')];
  const file = { tracks: infos } as unknown as FileInfo;
  const tracks = file.tracks.map(newTrack);
  assert.deepEqual(ruleFor(file, tracks), {});
  tracks[1].isKept = false;
  assert.deepEqual(ruleFor(file, tracks), { audio: ['jpn'] });
  // This file has no French subtitles, but others may.
  const before = { audio: ['jpn'], subtitle: ['eng', 'fra'] };
  assert.deepEqual(ruleFor(file, tracks, before), before);
  tracks[2].isKept = false;
  assert.deepEqual(ruleFor(file, tracks, before), { audio: ['jpn'], subtitle: [] });
  tracks[1].isKept = true;
  assert.deepEqual(ruleFor(file, tracks, before), { subtitle: [] });
});

test('knows other codes of languages', () => {
  assert.ok(isLanguage('deu', 'ger') && isLanguage('ger', 'de') && isLanguage('por', 'pt-BR'));
  assert.ok(!isLanguage('pt-BR', 'por') && !isLanguage('jpn', 'eng'));
  assert.equal(languageNames(['jpn', 'ger', 'qaa'], 'or'), 'Japanese, German or qaa');
});

test('finds what is different in names', () => {
  const split = (...names: string[]) => [...splitNames(names).values()].map((parts) => parts.join('|'));
  const moonforge = (part: string) => `[Lantern] Moonforge no Yoru - ${part} encoded.mkv`;
  assert.deepEqual(
    split(moonforge('01 (1080p) [0A1B2C3D]'), moonforge('02 (1080p) [4E5F6A7B]'), 'Whiplash.mkv'),
    [
      '[Lantern] Moonforge no Yoru - |01| (1080p) [0A1B2C3D] encoded.mkv',
      '[Lantern] Moonforge no Yoru - |02| (1080p) [4E5F6A7B] encoded.mkv',
      '|Whiplash.mkv|',
    ],
  );
  // Another series of the same people does not count.
  assert.deepEqual(split('[Lantern] Calypso - 3.mkv', '[Lantern] Calypso - 4.mkv', moonforge('1'))[0], '[Lantern] Calypso - |3|.mkv');
  // The episode stays in view, also if it has several parts.
  assert.deepEqual(split('Calypso.S01E01.Part.A.mkv', 'Calypso.S01E01.Part.B.mkv', 'Calypso.S01E02.mkv'), [
    'Calypso.|S01E01.Part.A|.mkv',
    'Calypso.|S01E01.Part.B|.mkv',
    'Calypso.|S01E02|.mkv',
  ]);
  assert.deepEqual(split('Whiplash.mkv', 'Whiplash.mkv'), ['|Whiplash.mkv|']);
  // One that is alone.
  assert.deepEqual(split(moonforge('07 - Rain')), [
    '[Lantern] Moonforge no Yoru - |07| - Rain encoded.mkv',
  ]);
  assert.deepEqual(split('Calypso.S01E01.Rain.mkv'), ['Calypso.|S01E01|.Rain.mkv']);
  assert.deepEqual(split('Whiplash 2 2014 1080p.mkv'), ['|Whiplash 2 2014 1080p.mkv|']);
  assert.deepEqual(['Calypso 10', 'Calypso 2'].sort(byName), ['Calypso 2', 'Calypso 10']);
});

test('finds the places of finished files', () => {
  const source = 'D:\\Videos\\Moonforge 1.5.mkv';
  assert.equal(targetFor(source), 'D:\\Videos\\Moonforge 1.5 encoded');
  assert.equal(targetFor(source, 'E:\\', ''), 'E:\\Moonforge 1.5');
  assert.equal(targetFor('/videos/Calypso.mkv', '/encoded', ' small'), '/encoded/Calypso small');

  const videos = ['D:\\Calypso.mkv', 'D:\\Calypso 2.mkv', 'D:\\Calypso encoded.mkv'];
  const others = ['D:\\Calypso.eng.srt', 'D:\\calypso 2.srt', 'D:\\Whiplash.srt'];
  assert.deepEqual(filesOf(videos[0], videos, others), ['D:\\Calypso.eng.srt']);
  assert.deepEqual(filesOf(videos[1], videos, others), ['D:\\calypso 2.srt']);
  assert.deepEqual(findResults(videos), ['D:\\Calypso encoded.mkv']);
  assert.deepEqual(findResults(videos, ''), []);
});

test('says what templates do', () => {
  const [template] = firstTemplates();
  assert.deepEqual(describe(template), ['AV1 · Quality 100', 'All sound and subtitles']);
  const filters = [{ name: 'CAS', isOn: true, values: {} }];
  const languages = { audio: ['jpn'], subtitle: [] };
  assert.deepEqual(describe({ ...template, values: { mode: 1, size: 300 }, filters, languages }), [
    'AV1 · 300 MB · CAS',
    'jpn sound, no subtitles',
  ]);
});

test('takes subtitles from other files', () => {
  const inside: TrackInfo = {
    index: 0,
    file: null,
    kind: 'subtitle',
    codec: 'Timed text',
    language: 'eng',
    name: null,
    isDefault: false,
    isForced: false,
    canCopy: true,
    canConvert: true,
    fitsMp4: true,
    bytes: null,
    packets: null,
    marks: [],
    delay: 0,
  };
  const added = { ...inside, file: 'D:\\Whiplash.srt', codec: 'SRT', canCopy: false, fitsMp4: false };
  assert.notEqual(trackKey(inside), trackKey(added));
  assert.deepEqual(actions(inside), ['Copy', 'ASS']);
  assert.deepEqual(actions(added), ['ASS']);
  assert.deepEqual(actions({ ...inside, kind: 'audio' }), ['Copy', 'Opus', 'FLAC']);
  assert.equal(fitsMp4(newTrack(inside), inside), true);
  assert.equal(fitsMp4({ ...newTrack(inside), action: 'ASS' }, inside), false);
  assert.equal(fitsMp4(newTrack(added), added), false);

  const infos = [inside, added];
  const file = { tracks: infos, attachments: [] } as unknown as FileInfo;
  const { tracks } = containerJob(file, newContainer(), infos.map(newTrack));
  assert.deepEqual(
    tracks.map(({ index, file, action }) => [index, file, action]),
    [[0, null, 'copy'], [0, 'D:\\Whiplash.srt', 'ass']],
  );
  assert.deepEqual(withoutPairs(['a.IDX', 'a.sub', 'b.sub']), ['a.IDX', 'b.sub']);
});

test('tells tracks apart without trusting names', () => {
  const track = (kind: string, codec: string, name: string | null, more = {}) =>
    ({ kind, codec, name, language: 'eng', file: null, bytes: null, marks: [], ...more }) as unknown as TrackInfo;
  const tracks = [
    track('audio', 'TrueHD 7.1', 'Calypso Atmos', { bytes: 30_000_000 }),
    track('audio', 'AC-3 5.1', null, { file: 'D:\\Whiplash.ac3', bytes: 1000, delay: -21 }),
    track('subtitle', 'SRT', 'Calypso'),
    track('subtitle', 'SRT', 'Calypso SDH'),
    track('subtitle', 'SRT', 'Calypso', { marks: ['SDH'] }),
    track('subtitle', 'PGS', 'Calypso', { isForced: true }),
  ];
  const file = { tracks, attachments: [], video: { duration: 60 } } as unknown as FileInfo;
  assert.deepEqual(
    tracks.map((_, place) => trackNotes(file, place)),
    [
      ['TrueHD 7.1', '4000 kb/s'],
      ['AC-3 5.1', 'Whiplash.ac3'],
      ['SRT', 'Calypso'],
      ['SRT', 'Calypso SDH'],
      ['SRT', 'SDH'],
      ['PGS', 'Forced'],
    ],
  );
  const added = containerJob(file, newContainer(), [{ ...newTrack(tracks[1]), isKept: true }].flatMap((t) => [t, t]));
  assert.deepEqual(added.tracks.map(({ isSound, delay }) => [isSound, delay]), [[true, -21], [true, -21]]);
});

test('keeps metadata only if asked to', () => {
  const file = { tracks: [], attachments: [] } as unknown as FileInfo;
  const plain = newContainer();
  assert.equal(containerJob(file, plain, []).container.keepsOrigin, false);
  const kept = { ...plain, keepsOrigin: true };
  assert.equal(containerJob(file, kept, []).container.keepsOrigin, true);
  assert.equal(countChanges(file, kept, []), 1);
});

test('forgets values that change nothing', () => {
  const quant = findOption('x265', 'quant');
  assert.deepEqual(withValue('x265', {}, quant, 20), {});
  assert.deepEqual(withValue('x265', {}, quant, 18), { quant: 18 });
  assert.deepEqual(withValue('x265', { quant: 18 }, quant, 20), {});
  assert.deepEqual(words('--a b="c d"  e'), ['--a', 'b=c d', 'e']);
});

test('reads the colors of encoders', () => {
  const line = '\x1b[1m 42 %\x1b[0m  \x1b[32m███\x1b[0m\x1b[90m░░\x1b[0m  9 fps';
  assert.deepEqual(
    styled(line).map((part) => part.style),
    ['strong', '', 'good', 'weak', ''],
  );
  assert.equal(plain(line), ' 42 %  ███░░  9 fps');
  assert.deepEqual(styled(''), []);
});

test('keeps HDR metadata where it can', () => {
  const dolbyVision = { profile: '7 FEL', result: '8.1' };
  const file = { video: { hdr: { dolbyVision, hdr10Plus: true } } } as FileInfo;
  const target = { encoder: 'av1', isEightBit: false, isToneMapped: false } as const;
  const rows = hdrRows(file, target);
  assert.deepEqual(rows.map(({ note }) => note), ['Profile 7 FEL to 8.1', '']);
  const all = { dolbyVision: true, hdr10Plus: true };
  assert.deepEqual(hdrJob(rows, { ...all, hdr10Plus: false }, crop), {
    dolbyVision: true,
    hdr10Plus: false,
    crop: [0, 140, 0, 140],
  });
  for (const other of [{ encoder: 'x264' as const }, { isEightBit: true }, { isToneMapped: true }]) {
    const job = hdrJob(hdrRows(file, { ...target, ...other }), all, { ...crop, isOn: false });
    assert.deepEqual(job, { dolbyVision: false, hdr10Plus: false, crop: [0, 0, 0, 0] });
  }
});

test('finds tracers to update', () => {
  const sources: [string, string][] = [
    ['aac-tracer', 'main'],
    ['av1-tracer', ''],
    ['mkv-tracer', 'D:\\code\\mkv-tracer'],
  ];
  const versions = { 'aac-tracer': 'a', 'av1-tracer': 'b', 'mkv-tracer': 'c' };
  assert.deepEqual(newTracers(sources, versions, null), []);
  assert.deepEqual(newTracers(sources, versions, versions), ['mkv-tracer']);
  const latest = { ...versions, 'av1-tracer': 'd' };
  assert.deepEqual(newTracers(sources, versions, latest), ['av1-tracer', 'mkv-tracer']);
});

test('brings tracks back after an update', () => {
  const info = (index: number, file?: string) =>
    ({ index, file, kind: 'subtitle', codec: 'SRT', language: 'eng', canConvert: true }) as TrackInfo;
  const added = 'D:\\Moonforge.srt';
  const file = { tracks: [info(1), info(0, added), info(1, added), info(2)] } as FileInfo;
  assert.deepEqual(addedFiles(file, 'subtitle'), [added]);
  assert.deepEqual(addedFiles(file, 'audio'), []);
  const tracks = file.tracks.map(newTrack);
  const named = { ...tracks[0], name: 'Calypso', isKept: false };
  // The second one of the added file had been removed, and the last one is new in the video.
  const saved: [string, typeof named][] = [
    [trackKey(file.tracks[0]), named],
    [trackKey(file.tracks[1]), tracks[1]],
  ];
  const back = restoreTracks(file, tracks, saved);
  assert.deepEqual(back.file.tracks, [file.tracks[0], file.tracks[1], file.tracks[3]]);
  assert.deepEqual(back.tracks, [named, tracks[1], tracks[3]]);
});

test('knows how much there is besides the video', () => {
  const track = (kind: string, codec: string, bytes: number | null, packets: number) =>
    ({ index: 1, kind, codec, bytes, packets, canCopy: true, canConvert: true }) as TrackInfo;
  const file = {
    tracks: [track('audio', 'AAC 2.0', 4000, 100), track('subtitle', 'ASS', 500, 10)],
    attachments: [{ name: 'Calypso.ttf', size: 300 }, { name: 'Moonforge.ttf', size: 70 }],
  } as FileInfo;
  const length = { kept: 1000, frames: 1000, fps: 25, factor: 1 };
  const container = newContainer();
  const tracks = file.tracks.map(newTrack);
  const rest = (changes = {}, sizes = {}) => restOf(file, tracks, container, sizes, { ...length, ...changes });
  assert.deepEqual(rest(), { bytes: 8000 + 4800 + 580 + 370, isComplete: true });
  // Cuts make the tracks shorter, but not the attachments.
  assert.equal(rest({ kept: 500 }).bytes, 4000 + 2400 + 290 + 370);
  assert.equal(rest({ factor: 2 }).bytes, 16000 + 4800 + 580 + 370);
  container.dropped = [0];
  container.added = ['D:\\Whiplash.ttf'];
  assert.equal(rest({}, { 'D:\\Whiplash.ttf': 25 }).bytes, 8000 + 4800 + 580 + 95);
  container.isMp4 = true;
  assert.equal(rest().bytes, 8000 + 4800 + 580);
  tracks[1].isKept = false;
  tracks[0].action = 'Opus';
  assert.equal(rest().bytes, 8000 + (128 * 125 + 400) * 40);
  tracks[0].action = 'FLAC';
  assert.deepEqual(rest(), { bytes: 8000, isComplete: false });
  file.tracks[0].codec = 'PCM 2.0';
  assert.deepEqual(rest(), { bytes: 8000 + 2400 + 800, isComplete: true });
});

test('moves jobs', () => {
  const ids = [1, 2, 3, 4, 5];
  assert.deepEqual(moved(ids, [2, 4], 'up'), [2, 1, 4, 3, 5]);
  assert.deepEqual(moved(ids, [1, 2, 4], 'up'), [1, 2, 4, 3, 5]);
  assert.deepEqual(moved(ids, [2, 3, 5], 'down'), [1, 4, 2, 3, 5]);
  assert.deepEqual(moved(ids, [4, 2], 'top'), [2, 4, 1, 3, 5]);
  assert.deepEqual(moved(ids, [1, 3], 'bottom'), [2, 4, 5, 1, 3]);
  assert.deepEqual(dropped(ids, [1, 4], 2), [2, 1, 4, 3, 5]);
  assert.deepEqual(dropped(ids, [1], 5), [2, 3, 4, 5, 1]);
});

test('tells encoders about the colors of the source', () => {
  const av1: Pair[] = [
    ['--primaries', 'bt2020'],
    ['--transfer', 'pq'],
    ['--matrix', 'bt2020nc'],
    ['--chroma', 'topleft'],
    ['--max-cll', '1000,400'],
  ];
  const file = { video: { colors: { av1, x264: [], x265: [] } } } as unknown as FileInfo;
  const source = colorOptions(file, 'av1', false);
  assert.equal(colorNote(source, 'av1', {}), 'BT.2020, PQ');
  assert.equal(colorNote([['--range', 'full']], 'av1', {}), '');

  const values = withValue('av1', {}, findOption('av1', 'transfer'), 3);
  assert.equal(colorNote(source, 'av1', values), 'BT.2020, HLG');
  const [options] = passes('av1', values);
  assert.deepEqual(options.slice(-2), ['--transfer', 'hlg']);
  assert.deepEqual(missing(source, options), av1.filter(([name]) => name !== '--transfer'));

  // Tone mapping leaves nothing of them.
  assert.equal(
    colorOptions(file, 'av1', true).flat().join(' '),
    '--primaries bt709 --transfer bt709 --matrix bt709 --chroma left',
  );
});

test('keeps to a size or to a bitrate, whichever was set last', () => {
  const bitrate = findOption('av1', 'bitrate');
  const sized = withSize({ mode: 1, bitrate: 1343, speed: 1 }, 256);
  assert.deepEqual(sized, { mode: 1, speed: 1, size: 256 });
  assert.equal(wantedSize('av1', sized), 256);
  assert.equal(wantedSize('av1', { ...sized, mode: 0 }), null);
  assert.equal(wantedSize('x265', { mode: 3, size: 256 }), 256);
  // Other settings leave the size as it is. Even the usual bitrate replaces it.
  assert.equal(withValue('av1', sized, findOption('av1', 'speed'), 4).size, 256);
  assert.deepEqual(withValue('av1', sized, bitrate, 1500), { mode: 1, speed: 1, bitrate: 1500 });
  assert.deepEqual(withValue('av1', sized, bitrate, 2000), { mode: 1, speed: 1 });
});

test('finds the bitrate for a size', () => {
  const rest = { bytes: 24 * 1024 ** 2, isComplete: true };
  const sizeWith = (rate: number, seconds: number) => (rate * 125 * seconds + rest.bytes) / 1024 ** 2;
  for (const seconds of [60, 1420, 2700]) {
    assert.ok(Math.abs(sizeWith(bitrateFor(256, rest, seconds), seconds) - 256) < 0.2);
  }
  assert.equal(bitrateFor(20, rest, 1420), 1);
  assert.equal(bitrateFor(4000, rest, 1), 1_000_000);
});
