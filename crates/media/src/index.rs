//! Finds pictures by their number.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use std::{env, fs, process};

use crate::source::Reader;
use crate::{Picture, Source, SourceError, Stream, Trouble, TroubleKind, VideoDecoder};

/// Changes whenever the files with an index do.
const MARK: &[u8; 8] = b"TFindex2";

/// A picture in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// When to show it, in nanoseconds.
    pub time: i64,
    /// Its place in the file, which is the order to decode in.
    pub order: usize,
    /// Whether decoding can start here.
    pub is_key: bool,
}

/// How much a stream has in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Amount {
    pub bytes: u64,
    pub packets: u64,
}

impl Amount {
    fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.packets += 1;
    }
}

/// How far the search for all pictures is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Scan {
    /// The part that is done, from 0 to 1.
    pub done: f64,
    /// The bytes of the file that are behind it, if that is known.
    pub position: Option<u64>,
    pub pictures: usize,
    /// When the last picture is shown, in nanoseconds.
    pub time: i64,
    /// How many places were left out because they are damaged.
    pub damaged: usize,
}

/// How many pictures to find before telling about it.
const STEP: usize = 64;

/// Finds out whether skipping what is in the packets is faster than reading it.
/// Most drives are quicker at skipping, but hard disks can lose a lot of time with
/// each jump. So this tries both for a moment and keeps what gets further.
struct Pace {
    skips: bool,
    start: Instant,
    /// Where the current try began.
    from: u64,
    /// Bytes per second of the first try.
    first: Option<f64>,
    is_decided: bool,
}

impl Pace {
    const TRY: Duration = Duration::from_millis(500);

    fn new(from: u64) -> Pace {
        Pace {
            skips: false,
            start: Instant::now(),
            from,
            first: None,
            is_decided: false,
        }
    }

    fn update(&mut self, position: u64, elapsed: Duration) {
        if self.is_decided || elapsed < Pace::TRY {
            return;
        }
        let speed = position.saturating_sub(self.from) as f64 / elapsed.as_secs_f64();
        match self.first {
            None => {
                self.first = Some(speed);
                self.skips = true;
                self.from = position;
                self.start = Instant::now();
            }
            Some(first) => {
                self.skips = speed > first;
                self.is_decided = true;
            }
        }
    }
}

/// All pictures of a video stream, in the order in which they are shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    entries: Vec<Entry>,
    /// Those of all streams of the file, by their index.
    amounts: Vec<Amount>,
}

impl Index {
    fn new(packets: impl Iterator<Item = (i64, bool)>) -> Index {
        let mut entries: Vec<Entry> = packets
            .enumerate()
            .map(|(order, (time, is_key))| Entry {
                time,
                order,
                is_key,
            })
            .collect();
        entries.sort_by_key(|entry| (entry.time, entry.order));
        entries.dedup_by_key(|entry| entry.time);
        Index {
            entries,
            amounts: Vec::new(),
        }
    }

    /// Looks through a whole file. `progress` hears about it now and then, and at
    /// the end.
    pub fn scan(
        source: &mut Source,
        stream: usize,
        mut progress: impl FnMut(Scan),
    ) -> Result<Index, SourceError> {
        if let Reader::Mp4(file) = &source.reader {
            // This format has a table.
            let track = &file.tracks()[stream];
            let end = i64::try_from(track.duration()).unwrap_or(i64::MAX);
            let samples = track.samples();
            let shown = samples.filter(|sample| {
                sample.time + i64::from(sample.duration) > 0 && (sample.time < end || end == 0)
            });
            let packets = shown.map(|sample| (track.nanoseconds(sample.time), sample.is_key));
            let amounts = file.tracks().iter().map(|track| {
                let mut amount = Amount::default();
                for sample in track.samples() {
                    amount.add(sample.size.into());
                }
                amount
            });
            let amounts = amounts.collect();
            return Ok(Index {
                amounts,
                ..Index::new(packets)
            });
        }
        // The others only have to be measured. The first one says where to start.
        let count = source.streams().len();
        let others = (0..count).filter(|&other| other != stream);
        let all: Vec<usize> = std::iter::once(stream).chain(others).collect();
        source.select(&all);
        source.seek(0)?;
        let length = source.duration().unwrap_or(0).max(1) as f64;
        let mut packets = Vec::new();
        let mut scan = Scan::default();
        let mut amounts = vec![Amount::default(); count];
        let mut pace = Pace::new(source.position().unwrap_or(0));
        loop {
            match source.next_found(pace.skips) {
                Ok(Some(packet)) => {
                    if let Some(amount) = amounts.get_mut(packet.stream) {
                        amount.add(packet.size);
                    }
                    if packet.stream != stream {
                        continue;
                    }
                    let Some(time) = packet.time.filter(|_| packet.is_shown) else {
                        continue;
                    };
                    packets.push((time, packet.is_key));
                    if packets.len().is_multiple_of(STEP) {
                        scan = Scan {
                            done: (time as f64 / length).clamp(0.0, 1.0),
                            position: source.position(),
                            pictures: packets.len(),
                            time,
                            ..scan
                        };
                        progress(scan);
                        if let Some(position) = scan.position {
                            pace.update(position, pace.start.elapsed());
                        }
                    }
                }
                Ok(None) => break,
                Err(error) if error.is_final => return Err(error),
                // The damaged part is left out.
                Err(_) => scan.damaged += 1,
            }
        }
        progress(Scan {
            done: 1.0,
            position: source.position(),
            pictures: packets.len(),
            ..scan
        });
        Ok(Index {
            amounts,
            ..Index::new(packets.into_iter())
        })
    }

    /// The same, but quick if this was done before with the same file.
    pub fn open(
        path: &Path,
        source: &mut Source,
        stream: usize,
        progress: impl FnMut(Scan),
    ) -> Result<Index, SourceError> {
        if let Some(index) = Index::known(path, stream) {
            return Ok(index);
        }
        let index = Index::scan(source, stream, progress)?;
        if let Some(store) = store_of(path, stream) {
            // It is only slower without.
            let _ = index.save(&store);
        }
        Ok(index)
    }

    /// What [`Index::open`] found before in the same file.
    pub fn known(path: &Path, stream: usize) -> Option<Index> {
        Index::load(&store_of(path, stream)?).ok()
    }

    fn load(path: &Path) -> io::Result<Index> {
        let mut file = BufReader::new(fs::File::open(path)?);
        let mut mark = [0; 8];
        file.read_exact(&mut mark)?;
        if mark != *MARK {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        let (numbers, _) = data.as_chunks::<8>();
        let (count, numbers) = numbers.split_first().ok_or(io::ErrorKind::InvalidData)?;
        let count = usize::try_from(u64::from_le_bytes(*count)).ok();
        let split = count.and_then(|count| numbers.split_at_checked(count.checked_mul(2)?));
        let (amounts, numbers) = split.ok_or(io::ErrorKind::InvalidData)?;
        let amounts = amounts.as_chunks::<2>().0.iter();
        let amounts = amounts.map(|&[bytes, packets]| Amount {
            bytes: u64::from_le_bytes(bytes),
            packets: u64::from_le_bytes(packets),
        });
        let entries = numbers.as_chunks::<2>().0.iter().map(|&[time, rest]| {
            let time = i64::from_le_bytes(time);
            let rest = u64::from_le_bytes(rest);
            Entry {
                time,
                order: (rest >> 1) as usize,
                is_key: rest & 1 != 0,
            }
        });
        Ok(Index {
            entries: entries.collect(),
            amounts: amounts.collect(),
        })
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Another process may be about to read it.
        let unfinished = path.with_extension(process::id().to_string());
        let mut file = BufWriter::new(fs::File::create(&unfinished)?);
        file.write_all(MARK)?;
        file.write_all(&(self.amounts.len() as u64).to_le_bytes())?;
        for amount in &self.amounts {
            file.write_all(&amount.bytes.to_le_bytes())?;
            file.write_all(&amount.packets.to_le_bytes())?;
        }
        for entry in &self.entries {
            file.write_all(&entry.time.to_le_bytes())?;
            let rest = (entry.order as u64) << 1 | u64::from(entry.is_key);
            file.write_all(&rest.to_le_bytes())?;
        }
        file.into_inner()?;
        fs::rename(unfinished, path)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How much a stream of the file has in it, also one that is not video.
    pub fn amount(&self, stream: usize) -> Option<Amount> {
        self.amounts.get(stream).copied()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// When a picture is shown, in nanoseconds.
    pub fn time(&self, number: usize) -> i64 {
        self.entries.get(number).map_or(0, |entry| entry.time)
    }

    /// How long a picture is shown, in nanoseconds. The last one gets the usual
    /// time.
    pub fn duration(&self, number: usize) -> i64 {
        match self.entries.get(number..number + 2) {
            Some([this, next]) => next.time - this.time,
            _ => {
                let (n, d) = self.frame_rate();
                (1_000_000_000 * i64::from(d)) / i64::from(n)
            }
        }
    }

    /// Pictures per second, as a fraction.
    pub fn frame_rate(&self) -> (u32, u32) {
        let (Some(first), Some(last)) = (self.entries.first(), self.entries.last()) else {
            return (25, 1);
        };
        let span = (last.time - first.time) as f64 / 1e9;
        let count = (self.entries.len() - 1) as f64;
        if count == 0.0 || span <= 0.0 {
            return (25, 1);
        }
        let rate = count / span;
        // Times in MKV files are rounded to milliseconds, which matters most in
        // short files.
        let tolerance = (0.0011 / span).max(0.000_05);
        let whole = [24, 25, 30, 50, 60, 48, 15, 12, 100, 120, 144, 240];
        let usual = whole.iter().map(|&n| (n, 1));
        let slowed = [24, 30, 60, 120, 48, 15, 12, 240].map(|n| (n * 1000, 1001));
        let near = usual.chain(slowed).map(|(n, d)| {
            let distance = (rate / (f64::from(n) / f64::from(d)) - 1.0).abs();
            (distance, (n, d))
        });
        let near = near.min_by(|a, b| a.0.total_cmp(&b.0));
        match near {
            Some((distance, rate)) if distance <= tolerance => rate,
            _ => ((rate * 1000.0).round().max(1.0) as u32, 1000),
        }
    }

    /// Numbers of pictures all over the video to look at, each with one before
    /// and after it. They follow a key picture if one is near, because decoding
    /// starts there.
    pub fn samples(&self, count: usize) -> Vec<usize> {
        let Some(last) = self.len().checked_sub(2).filter(|&last| last > 0) else {
            return Vec::new();
        };
        let keys = self.entries.iter().enumerate();
        let keys: Vec<usize> = keys
            .filter(|(_, entry)| entry.is_key)
            .map(|(number, _)| number)
            .collect();
        let apart = last / count.max(1);
        let places = (0..count).map(|place| {
            let middle = last * (2 * place + 1) / (2 * count);
            let next = keys.partition_point(|&key| key <= middle);
            let around = [next.checked_sub(1), Some(next)].into_iter().flatten();
            let near = around.filter_map(|at| keys.get(at).copied());
            let key = near.min_by_key(|key| key.abs_diff(middle));
            let key = key.filter(|key| key.abs_diff(middle) <= apart / 2);
            // Repeated fields come back every five pictures. Key pictures can be as
            // regular, so this goes through all five.
            let number = key.map_or(middle, |key| key + 1 + place % 5);
            number.clamp(1, last)
        });
        let mut places: Vec<usize> = places.collect();
        places.sort_unstable();
        places.dedup();
        places
    }

    /// Whether all pictures are shown for the same time.
    pub fn is_constant(&self) -> bool {
        let (n, d) = self.frame_rate();
        let step = 1e9 * f64::from(d) / f64::from(n);
        let start = self.time(0) as f64;
        let is_near = |(number, entry): (usize, &Entry)| {
            (entry.time as f64 - start - number as f64 * step).abs() < 0.4 * step
        };
        self.entries.iter().enumerate().all(is_near)
    }
}

/// The file with the index of a stream.
fn store_of(path: &Path, stream: usize) -> Option<PathBuf> {
    let facts = fs::metadata(path).ok()?;
    let mut hasher = DefaultHasher::new();
    path.canonicalize().ok()?.hash(&mut hasher);
    facts.len().hash(&mut hasher);
    let changed = facts.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    changed.as_nanos().hash(&mut hasher);
    stream.hash(&mut hasher);
    let name = format!("{:016x}.index", hasher.finish());
    Some(env::temp_dir().join("tracerforge").join(name))
}

/// How many pictures to remember at least. Filters ask for those around the
/// current one.
const REMEMBERED: usize = 12;

/// How many samples to remember, if the pictures are small.
const REMEMBERED_SAMPLES: usize = 150_000_000;

/// How far to read on instead of jumping.
const NEAR: usize = 8;

/// Decodes any picture of a stream by its number.
pub struct Seeker {
    source: Source,
    stream: Stream,
    decoder: VideoDecoder,
    index: Index,
    /// The number of the picture that is shown at a time.
    numbers: HashMap<i64, usize>,
    /// Places and times of the pictures where decoding can start.
    keys: Vec<Entry>,
    /// The latest ones, with their numbers.
    pictures: VecDeque<(usize, Arc<Picture>)>,
    /// The first ones of the video, by their numbers. Many filters look at them
    /// to learn about the rest.
    first: HashMap<usize, Arc<Picture>>,
    /// The place of the last packet that went to the decoder.
    position: Option<usize>,
    /// The number of the last picture that came out since the last jump.
    last: Option<usize>,
    /// The number of the picture where decoding started. What is shown before it
    /// but comes after it in the file lacks what it was predicted from.
    first_whole: usize,
    is_at_end: bool,
}

impl Seeker {
    pub fn new(mut source: Source, stream: usize, index: Index) -> Result<Seeker, Trouble> {
        let stream = source.streams()[stream].clone();
        let decoder = VideoDecoder::new(&stream)?;
        source.select(&[stream.index]);
        let entries = index.entries().iter();
        let numbers = entries.clone().enumerate();
        let numbers = numbers
            .map(|(number, entry)| (entry.time, number))
            .collect();
        let mut keys: Vec<Entry> = entries.filter(|entry| entry.is_key).copied().collect();
        keys.sort_by_key(|entry| entry.order);
        Ok(Seeker {
            source,
            stream,
            decoder,
            index,
            numbers,
            keys,
            pictures: VecDeque::new(),
            first: HashMap::new(),
            position: None,
            last: None,
            first_whole: 0,
            is_at_end: false,
        })
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    pub fn stream(&self) -> &Stream {
        &self.stream
    }

    /// Where to start decoding for a picture. Those that are shown before a key
    /// picture but come after it in the file need what is in front of it.
    fn start_of(&self, entry: Entry) -> Option<Entry> {
        let before = self.keys.partition_point(|key| key.order <= entry.order);
        let mut before = self.keys[..before].iter().rev();
        before.find(|key| key.time <= entry.time).copied()
    }

    /// Decodes a picture. If it is damaged, this gives the next best one.
    pub fn picture(&mut self, number: usize) -> Result<Arc<Picture>, Trouble> {
        let found = self.pictures.iter().find(|(known, _)| *known == number);
        if let Some((_, picture)) = found {
            return Ok(picture.clone());
        }
        if let Some(picture) = self.first.get(&number) {
            return Ok(picture.clone());
        }
        let entry = self.index.entries().get(number).copied();
        let entry = entry.ok_or_else(|| {
            Trouble::new(TroubleKind::Missing, "there is no picture with this number")
        })?;
        let start = self.start_of(entry);
        if self.must_jump(number, start) {
            self.jump(start.map_or(0, |start| start.time))?;
        }
        let mut trouble = None;
        loop {
            match self.decoder.next_picture() {
                Ok(Some(picture)) => {
                    let known = picture.tag.and_then(|tag| self.numbers.get(&tag));
                    let known = known.copied();
                    let this = known.unwrap_or_else(|| self.last.map_or(0, |last| last + 1));
                    let picture = Arc::new(picture);
                    self.last = Some(this);
                    if this < self.first_whole {
                        continue;
                    }
                    self.pictures.push_back((this, picture.clone()));
                    if this < NEAR {
                        self.first.insert(this, picture.clone());
                    }
                    let samples: usize = picture.planes.iter().map(|p| p.width * p.height).sum();
                    let most = (REMEMBERED_SAMPLES / samples.max(1)).clamp(REMEMBERED, 48);
                    if self.pictures.len() > most {
                        self.pictures.pop_front();
                    }
                    if this >= number {
                        return Ok(picture);
                    }
                    continue;
                }
                Ok(None) if self.is_at_end => break,
                Ok(None) => {}
                Err(error) => trouble = Some(error),
            }
            if let Err(error) = self.feed() {
                match error.kind {
                    TroubleKind::NoTracer | TroubleKind::Unsupported => return Err(error),
                    _ => trouble = Some(error),
                }
            }
        }
        match self.pictures.back() {
            Some((_, picture)) => Ok(picture.clone()),
            None => Err(trouble.unwrap_or_else(|| {
                Trouble::new(TroubleKind::Damaged, "the video ends before this picture")
            })),
        }
    }

    fn must_jump(&self, number: usize, start: Option<Entry>) -> bool {
        let Some(position) = self.position else {
            return true;
        };
        if self.last.is_some_and(|last| last >= number) {
            return true;
        }
        let is_far = number > self.last.unwrap_or(0) + NEAR;
        is_far && start.is_some_and(|start| start.order > position)
    }

    fn jump(&mut self, time: i64) -> Result<(), Trouble> {
        let failed = |error: SourceError| Trouble::new(TroubleKind::Damaged, error);
        self.source.seek(time).map_err(failed)?;
        self.decoder.reset();
        self.last = None;
        self.first_whole = self.numbers.get(&time).copied().unwrap_or(0);
        self.position = Some(0);
        self.is_at_end = false;
        Ok(())
    }

    /// Gives the next packet to the decoder.
    fn feed(&mut self) -> Result<(), Trouble> {
        match self.source.next_packet() {
            Ok(Some(packet)) => {
                if packet.stream != self.stream.index {
                    return Ok(());
                }
                let number = packet.time.and_then(|time| self.numbers.get(&time));
                if let Some(&number) = number {
                    self.position = Some(self.index.entries()[number].order);
                }
                self.decoder.decode(&packet.data, packet.time.unwrap_or(-1))
            }
            Ok(None) => {
                self.decoder.flush();
                self.is_at_end = true;
                Ok(())
            }
            Err(error) => {
                if error.is_final {
                    self.decoder.flush();
                    self.is_at_end = true;
                }
                Err(Trouble::new(TroubleKind::Damaged, error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regular(count: usize, step: f64) -> Index {
        // As in MKV files, in whole milliseconds.
        let times = (0..count).map(|n| ((n as f64 * step).round() as i64 * 1_000_000, n == 0));
        Index::new(times)
    }

    #[test]
    fn finds_the_frame_rate() {
        assert_eq!(regular(300, 1001.0 / 24.0).frame_rate(), (24000, 1001));
        assert_eq!(regular(3000, 1000.0 / 24.0).frame_rate(), (24, 1));
        assert_eq!(regular(40, 40.0).frame_rate(), (25, 1));
        assert_eq!(regular(5000, 1001.0 / 60.0).frame_rate(), (60000, 1001));
        assert_eq!(regular(1000, 1000.0 / 17.0).frame_rate(), (17000, 1000));
        assert_eq!(regular(1, 40.0).frame_rate(), (25, 1));
        assert!(regular(300, 1001.0 / 24.0).is_constant());
        let uneven = Index::new(
            [0, 40, 80, 300, 340]
                .map(|t| (t * 1_000_000, true))
                .into_iter(),
        );
        assert!(!uneven.is_constant());
        assert_eq!(uneven.duration(2), 220_000_000);
    }

    #[test]
    fn looks_near_key_pictures() {
        let index = |count: i64, step: i64| Index::new((0..count).map(|n| (n, n % step == 0)));
        let samples = index(16_000, 120).samples(16);
        assert_eq!(samples.len(), 16);
        let offsets: Vec<usize> = samples.iter().map(|number| number % 120).collect();
        assert_eq!(offsets[..6], [1, 2, 3, 4, 5, 1]);
        for (place, number) in samples.iter().enumerate() {
            assert!(number.abs_diff(1000 * place + 500) < 70, "{number}");
        }
        // With a single key picture, they still are all over the video.
        let samples = index(16_000, 16_000).samples(16);
        assert_eq!(samples.len(), 16);
        assert!(samples[15] > 15_000);
        assert_eq!(index(3, 1).samples(16), [1]);
        assert_eq!(index(2, 1).samples(16), []);
        assert_eq!(index(0, 1).samples(16), []);
    }

    #[test]
    fn keeps_what_is_faster() {
        let second = Duration::from_secs(1);
        for (position, skips) in [(1500, true), (1050, false)] {
            let mut pace = Pace::new(0);
            pace.update(50, second / 10);
            assert!(!pace.skips);
            pace.update(100, second);
            assert!(pace.skips);
            pace.update(position, second * if skips { 1 } else { 20 });
            assert_eq!(pace.skips, skips);
            pace.update(u64::MAX, second);
            assert_eq!(pace.skips, skips);
        }
    }

    #[test]
    fn sorts_by_time() {
        let index = Index::new([(0, true), (30, false), (10, false), (20, true)].into_iter());
        let orders: Vec<usize> = index.entries().iter().map(|entry| entry.order).collect();
        assert_eq!(orders, [0, 2, 3, 1]);
    }

    #[test]
    fn keeps_an_index() {
        let mut index = Index::new([(0, true), (30, false), (-10, false)].into_iter());
        index.amounts = [(700, 3), (90, 2)]
            .map(|(bytes, packets)| Amount { bytes, packets })
            .into();
        let name = format!("tracerforge-test-{}", process::id());
        let path = env::temp_dir().join(name).join("a.index");
        index.save(&path).unwrap();
        assert_eq!(Index::load(&path).unwrap(), index);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
