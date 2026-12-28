//! Image thumbnails, read in other threads so the screen does not freeze.
//!
//! Works in rounds. On each draw, the screen calls [`Thumbnails::get`] for the
//! visible images. The missing ones form the request list, replaced as a whole
//! on the next round: when scrolling through a folder with thousands of photos,
//! what has left the screen is no longer read.

use std::collections::HashMap;
use std::io::{self, BufReader, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

use crate::crash::THUMBNAIL_THREAD;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

/// Longest side of the stored thumbnail, in pixels. The list shows it smaller;
/// this is the size of the enlarged preview.
pub const MAX_SIDE: u32 = 320;
/// How many thumbnails stay in memory (at most about 400 KB each).
const MAX_CACHED: usize = 200;

const EXTENSIONS: [&str; 10] = ["jpg", "jpeg", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "ico"];

/// Does the name indicate an image format we can read?
pub fn is_image(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    EXTENSIONS.contains(&extension.as_str())
}

/// Image already reduced: 4 bytes per pixel (red, green, blue, opacity).
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// What there is to show for an image. `T` is the format each screen uses.
pub enum Preview<'a, T> {
    Ready(&'a T),
    Loading,
    /// Corrupted file, too large or of an unknown format.
    Unreadable,
}

struct Cached<T> {
    /// None: could not be read.
    preview: Option<T>,
    last_round: u64,
}

#[derive(Default)]
struct Requests {
    /// The last one is the next to be read.
    list: Vec<PathBuf>,
    shut_down: bool,
}

pub struct Thumbnails<T> {
    cache: HashMap<PathBuf, Cached<T>>,
    /// What the screen requested in this round and has not arrived yet.
    missing: Vec<PathBuf>,
    round: u64,
    requests: Arc<(Mutex<Requests>, Condvar)>,
    incoming: Receiver<(PathBuf, Option<Image>)>,
}

impl<T> Thumbnails<T> {
    /// `notify` is called when a thumbnail is ready.
    pub fn new(notify: impl Fn() + Clone + Send + 'static) -> Thumbnails<T> {
        let requests = Arc::new((Mutex::new(Requests::default()), Condvar::new()));
        let (sender, incoming) = channel();
        for _ in 0..2 {
            let (requests, sender, notify) = (requests.clone(), sender.clone(), notify.clone());
            let thread = std::thread::Builder::new().name(THUMBNAIL_THREAD.into());
            // Without memory for the thread, the list just goes without thumbnails.
            let _ = thread.spawn(move || {
                while let Some(path) = next(&requests) {
                    let image = load(&path);
                    if sender.send((path, image)).is_err() {
                        break;
                    }
                    notify();
                }
            });
        }
        Thumbnails { cache: HashMap::new(), missing: Vec::new(), round: 0, requests, incoming }
    }

    /// Starts a round: collects what is ready, publishes the requests of the
    /// previous round and discards the least used thumbnails.
    pub fn turn_round(&mut self, convert: impl Fn(Image) -> T) {
        while let Ok((path, image)) = self.incoming.try_recv() {
            let preview = image.map(&convert);
            self.cache.insert(path, Cached { preview, last_round: self.round });
        }
        let mut missing = std::mem::take(&mut self.missing);
        missing.retain(|path| !self.cache.contains_key(path));
        missing.reverse(); // the one at the top of the screen goes first
        let (requests, bell) = &*self.requests;
        requests.lock().unwrap().list = missing;
        bell.notify_all();

        if self.cache.len() > MAX_CACHED {
            let mut rounds: Vec<u64> = self.cache.values().map(|g| g.last_round).collect();
            rounds.sort_unstable_by(|a, b| b.cmp(a));
            // Half of them leave at once, so this is not repeated on every draw. Those of
            // the current round always stay.
            let cut = rounds[MAX_CACHED / 2].min(self.round);
            self.cache.retain(|_, g| g.last_round >= cut);
        }
        self.round += 1;
    }

    pub fn get(&mut self, path: &Path) -> Preview<'_, T> {
        match self.cache.get_mut(path) {
            Some(cached) => {
                cached.last_round = self.round;
                cached.preview.as_ref().map_or(Preview::Unreadable, Preview::Ready)
            }
            None => {
                if !self.missing.iter().any(|f| f == path) {
                    self.missing.push(path.to_path_buf());
                }
                Preview::Loading
            }
        }
    }

    /// Is there still an image requested in this round that has not arrived?
    pub fn loading(&self) -> bool {
        !self.missing.is_empty()
    }
}

impl<T> Drop for Thumbnails<T> {
    fn drop(&mut self) {
        self.requests.0.lock().unwrap().shut_down = true;
        self.requests.1.notify_all();
    }
}

/// Waits for the next request. None: time to shut down.
fn next(requests: &(Mutex<Requests>, Condvar)) -> Option<PathBuf> {
    let mut current = requests.0.lock().unwrap();
    loop {
        if current.shut_down {
            return None;
        }
        if let Some(path) = current.list.pop() {
            return Some(path);
        }
        current = requests.1.wait(current).unwrap();
    }
}

/// Reads and reduces an image. Any problem becomes None.
pub fn load(path: &Path) -> Option<Image> {
    // A malformed file may cause a panic inside the decoder. Here it stops at
    // this image instead of bringing the thread down.
    catch_unwind(AssertUnwindSafe(|| read(path).ok())).ok().flatten()
}

fn read(path: &Path) -> image::ImageResult<Image> {
    let mut file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file").into());
    }
    file.seek(SeekFrom::Start(0))?;
    // The format comes from the content, because the extension may be wrong.
    let mut reader = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    // A small file may declare a gigantic image to exhaust the memory. Above
    // these limits, it goes without a thumbnail.
    let mut limits = Limits::default();
    limits.max_image_width = Some(30_000);
    limits.max_image_height = Some(30_000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);

    let mut decoder = reader.into_decoder()?;
    // Phone photos come "lying down", with the right rotation noted in the
    // EXIF.
    let rotation = decoder.orientation();
    let mut image = DynamicImage::from_decoder(decoder)?;
    if image.width() > MAX_SIDE || image.height() > MAX_SIDE {
        image = image.thumbnail(MAX_SIDE, MAX_SIDE);
    }
    if let Ok(rotation) = rotation {
        image.apply_orientation(rotation);
    }
    let rgba = image.into_rgba8();
    Ok(Image { width: rgba.width() as usize, height: rgba.height() as usize, rgba: rgba.into_raw() })
}
