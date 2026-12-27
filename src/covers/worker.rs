//! Background threads that look covers up and load them from disk, so the
//! window never waits on the network or on decoding images.
//!
//! The app sends [`Job`]s and picks up [`CoverEvent`]s each frame; all
//! database writes stay on the UI thread.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use eframe::egui::ColorImage;
use image::DynamicImage;

use super::{
    Candidate, Query, Source,
    imaging::{self, COVER_HEIGHT, COVER_WIDTH, PREVIEW_HEIGHT, PREVIEW_WIDTH},
    matching::AUTO_MATCH,
    sources::{self, Endpoints, FetchError, Http},
};
use crate::{episodes::Guide, import::text::one_line, model::Cover};

const MAX_LOCAL_FILE_BYTES: u64 = 30 * 1024 * 1024;
const CHOICES: usize = 8;

pub enum Job {
    /// Look a cover up. `replace` swaps out an existing cover when a match is found;
    /// `user` marks a request someone is waiting for, which jumps the queue.
    Find {
        query: Query,
        replace: bool,
        user: bool,
    },
    /// Gather several possible covers for the picker.
    Choices { query: Query },
    /// Use a specific image from the web. `user` is false when a missing
    /// cover file is being downloaded again in the background. `details`
    /// come with an image picked from the cover choices.
    UseUrl {
        id: i64,
        url: String,
        source: String,
        user: bool,
        details: Option<Details>,
    },
    /// Fetch a TV show's episode guide from TVmaze.
    Episodes { id: i64, show: u64, user: bool },
    /// Use an image file from this computer.
    UseFile { id: i64, path: PathBuf },
    /// Load a cached cover for display.
    Load { file: String },
}

impl Job {
    fn uses_network(&self) -> bool {
        matches!(
            self,
            Self::Find { .. } | Self::Choices { .. } | Self::UseUrl { .. } | Self::Episodes { .. }
        )
    }

    /// Cover lookups are counted in the status bar; episode guides aren't.
    fn is_cover_lookup(&self) -> bool {
        self.uses_network() && !matches!(self, Self::Episodes { .. })
    }

    fn is_urgent(&self) -> bool {
        !matches!(
            self,
            Self::Find { user: false, .. }
                | Self::UseUrl { user: false, .. }
                | Self::Episodes { user: false, .. }
        )
    }
}

pub struct Choice {
    pub label: String,
    pub source: Source,
    /// The image URL that worked, to use if this one is picked.
    pub url: String,
    pub preview: ColorImage,
    pub details: Details,
}

/// What the match says about the item, for filling in what you left blank.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub source: Source,
    /// The source's own id: for TVmaze, the show's, which leads to its episode guide.
    pub key: String,
    /// Authors, a director or a developer.
    pub creator: Option<String>,
    pub year: Option<i32>,
    /// A book's page count.
    pub total: Option<u32>,
}

impl Details {
    pub fn of(candidate: &Candidate) -> Self {
        let names: Vec<String> = candidate
            .creators
            .iter()
            .map(|name| one_line(name))
            .filter(|name| !name.is_empty())
            .take(2)
            .collect();
        Self {
            source: candidate.source,
            key: candidate.key.clone(),
            creator: (!names.is_empty()).then(|| names.join(", ")),
            year: candidate.year,
            total: candidate.total,
        }
    }
}

pub enum CoverEvent {
    /// A cover was saved to disk for this item. `user` means someone is waiting
    /// on the result; `chosen` means they picked this image themselves.
    Found {
        id: i64,
        cover: Cover,
        replace: bool,
        user: bool,
        chosen: bool,
        details: Option<Details>,
    },
    /// A show's episode guide arrived, or couldn't be fetched.
    Guide {
        id: i64,
        show: u64,
        guide: Result<Guide, String>,
    },
    NotFound {
        id: i64,
        user: bool,
    },
    Failed {
        id: i64,
        message: String,
        user: bool,
    },
    Choices {
        id: i64,
        choices: Vec<Choice>,
    },
    Loaded {
        file: String,
        image: ColorImage,
    },
    LoadFailed {
        file: String,
    },
}

pub struct CoverWorker {
    network: Sender<Job>,
    disk: Sender<Job>,
    events: Receiver<CoverEvent>,
    pending: Arc<AtomicUsize>,
}

impl CoverWorker {
    /// Starts one thread for lookups and one for disk work. `wake` is called
    /// after each result so the UI repaints and picks it up.
    pub fn spawn(
        dir: PathBuf,
        endpoints: Endpoints,
        http: Box<dyn Http>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (network, network_jobs) = mpsc::channel();
        let (disk, disk_jobs) = mpsc::channel();
        let (events_out, events) = mpsc::channel();
        let pending = Arc::new(AtomicUsize::new(0));
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);

        let lookups = Lookups {
            dir: dir.clone(),
            endpoints,
            http,
        };
        let (out, count, notify) = (events_out.clone(), pending.clone(), wake.clone());
        thread::Builder::new()
            .name("covers-network".into())
            .spawn(move || network_loop(&lookups, &network_jobs, &out, &count, &*notify))
            .expect("start the cover lookup thread");
        thread::Builder::new()
            .name("covers-disk".into())
            .spawn(move || disk_loop(&dir, &disk_jobs, &events_out, &*wake))
            .expect("start the cover loading thread");

        Self {
            network,
            disk,
            events,
            pending,
        }
    }

    pub fn send(&self, job: Job) {
        if job.uses_network() {
            let counted = job.is_cover_lookup();
            if counted {
                self.pending.fetch_add(1, Ordering::SeqCst);
            }
            if self.network.send(job).is_err() && counted {
                self.pending.fetch_sub(1, Ordering::SeqCst);
            }
        } else {
            let _ = self.disk.send(job);
        }
    }

    /// Results that have arrived since the last call.
    pub fn poll(&self) -> Vec<CoverEvent> {
        self.events.try_iter().collect()
    }

    /// Network jobs queued or running.
    pub fn pending(&self) -> usize {
        self.pending.load(Ordering::SeqCst)
    }
}

fn network_loop(
    lookups: &Lookups,
    jobs: &Receiver<Job>,
    events: &Sender<CoverEvent>,
    pending: &AtomicUsize,
    wake: &(dyn Fn() + Send + Sync),
) {
    let mut queue: VecDeque<Job> = VecDeque::new();
    loop {
        if queue.is_empty() {
            match jobs.recv() {
                Ok(job) => queue.push_back(job),
                Err(_) => return,
            }
        }
        // Take everything waiting, so requests someone is waiting for jump the backlog.
        for job in jobs.try_iter() {
            if job.is_urgent() {
                queue.push_front(job);
            } else {
                queue.push_back(job);
            }
        }
        let Some(job) = queue.pop_front() else {
            continue;
        };
        let counted = job.is_cover_lookup();
        let event = lookups.run(job);
        if counted {
            pending.fetch_sub(1, Ordering::SeqCst);
        }
        if events.send(event).is_err() {
            return;
        }
        wake();
    }
}

fn disk_loop(
    dir: &Path,
    jobs: &Receiver<Job>,
    events: &Sender<CoverEvent>,
    wake: &(dyn Fn() + Send + Sync),
) {
    for job in jobs {
        let event = match job {
            Job::Load { file } => match imaging::load(dir, &file) {
                Ok(image) => CoverEvent::Loaded { file, image },
                Err(_) => CoverEvent::LoadFailed { file },
            },
            Job::UseFile { id, path } => match use_file(dir, id, &path) {
                Ok(cover) => CoverEvent::Found {
                    id,
                    cover,
                    replace: true,
                    user: true,
                    chosen: true,
                    details: None,
                },
                Err(error) => CoverEvent::Failed {
                    id,
                    message: format!("Couldn't use that file: {error}"),
                    user: true,
                },
            },
            _ => continue,
        };
        if events.send(event).is_err() {
            return;
        }
        wake();
    }
}

struct Lookups {
    dir: PathBuf,
    endpoints: Endpoints,
    http: Box<dyn Http>,
}

impl Lookups {
    fn run(&self, job: Job) -> CoverEvent {
        match job {
            Job::Find {
                query,
                replace,
                user,
            } => match with_retry(|| self.find(&query)) {
                Ok(Some((cover, details))) => CoverEvent::Found {
                    id: query.id,
                    cover,
                    replace,
                    user,
                    chosen: false,
                    details: Some(details),
                },
                Ok(None) => CoverEvent::NotFound { id: query.id, user },
                Err(error) => CoverEvent::Failed {
                    id: query.id,
                    message: format!("Couldn't look up a cover: {error}"),
                    user,
                },
            },
            Job::Choices { query } => match with_retry(|| self.choices(&query)) {
                Ok(choices) => CoverEvent::Choices {
                    id: query.id,
                    choices,
                },
                Err(error) => CoverEvent::Failed {
                    id: query.id,
                    message: format!("Couldn't look up covers: {error}"),
                    user: true,
                },
            },
            Job::UseUrl {
                id,
                url,
                source,
                user,
                details,
            } => {
                let result = self
                    .http
                    .get_bytes(&url)
                    .map_err(|error| error.to_string())
                    .and_then(|bytes| imaging::decode(&bytes))
                    .and_then(|image| store(&self.dir, id, &source, Some(&url), &image));
                match result {
                    Ok(cover) => CoverEvent::Found {
                        id,
                        cover,
                        replace: true,
                        user,
                        chosen: true,
                        details,
                    },
                    Err(error) => CoverEvent::Failed {
                        id,
                        message: format!("Couldn't use that image: {error}"),
                        user,
                    },
                }
            }
            Job::Episodes { id, show, .. } => {
                let url = format!("{}/shows/{show}/episodes", self.endpoints.tvmaze);
                let guide = with_retry(|| self.http.get_json(&url, &[]))
                    .map(|json| Guide::parse(&json))
                    .map_err(|error| error.to_string());
                CoverEvent::Guide { id, show, guide }
            }
            // Disk jobs never reach this thread; answer harmlessly if one does.
            Job::UseFile { id, .. } => CoverEvent::NotFound { id, user: true },
            Job::Load { file } => CoverEvent::LoadFailed { file },
        }
    }

    fn find(&self, query: &Query) -> Result<Option<(Cover, Details)>, FetchError> {
        let candidates = sources::search(&*self.http, &self.endpoints, query)?;
        for candidate in candidates.iter().filter(|c| c.score >= AUTO_MATCH).take(3) {
            if let Some((url, image)) = self.first_image(candidate) {
                return store(
                    &self.dir,
                    query.id,
                    candidate.source.name(),
                    Some(&url),
                    &image,
                )
                .map(|cover| Some((cover, Details::of(candidate))))
                .map_err(FetchError::BadData);
            }
        }
        Ok(None)
    }

    fn choices(&self, query: &Query) -> Result<Vec<Choice>, FetchError> {
        let candidates = sources::search(&*self.http, &self.endpoints, query)?;
        Ok(candidates
            .iter()
            .take(CHOICES)
            .filter_map(|candidate| {
                let (url, image) = self.first_image(candidate)?;
                let preview = imaging::fit_cover(&image, PREVIEW_WIDTH, PREVIEW_HEIGHT);
                Some(Choice {
                    label: candidate.label(),
                    source: candidate.source,
                    url,
                    preview: imaging::to_color_image(&preview),
                    details: Details::of(candidate),
                })
            })
            .collect())
    }

    /// The first of the candidate's image URLs that downloads and decodes.
    fn first_image(&self, candidate: &Candidate) -> Option<(String, DynamicImage)> {
        let urls = candidate.image_urls.iter();
        urls.filter(|url| self.endpoints.allows_image(url))
            .find_map(|url| {
                let bytes = self.http.get_bytes(url).ok()?;
                let image = imaging::decode(&bytes).ok()?;
                Some((url.clone(), image))
            })
    }
}

/// One retry after a pause if a site says we're asking too often.
fn with_retry<T>(attempt: impl Fn() -> Result<T, FetchError>) -> Result<T, FetchError> {
    match attempt() {
        Err(FetchError::RateLimited) => {
            thread::sleep(Duration::from_secs(12));
            attempt()
        }
        other => other,
    }
}

fn use_file(dir: &Path, id: i64, path: &Path) -> Result<Cover, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_LOCAL_FILE_BYTES {
        return Err("it's larger than 30 MB".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let image = imaging::decode(&bytes)?;
    let mut cover = store(
        dir,
        id,
        "Your image",
        Some(&format!("file:{}", path.display())),
        &image,
    )?;
    cover.url = None;
    Ok(cover)
}

fn store(
    dir: &Path,
    id: i64,
    source: &str,
    url: Option<&str>,
    image: &DynamicImage,
) -> Result<Cover, String> {
    let file = imaging::file_name(id, url.unwrap_or(source));
    imaging::save(
        dir,
        &file,
        &imaging::fit_cover(image, COVER_WIDTH, COVER_HEIGHT),
    )?;
    Ok(Cover {
        file,
        source: source.to_owned(),
        url: url.map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Mutex, time::Instant};

    use serde_json::{Value, json};

    use super::*;
    use crate::{covers::imaging::tests::sample_jpeg, model::MediaKind};

    /// A thread-safe fake serving canned responses by URL fragment.
    struct ServedHttp {
        json: Vec<(String, Value)>,
        bytes: HashMap<String, Vec<u8>>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Http for ServedHttp {
        fn get_json(&self, url: &str, query: &[(&str, String)]) -> Result<Value, FetchError> {
            let asked = format!(
                "{url}?{}",
                query
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("&")
            );
            self.asked.lock().unwrap().push(asked.clone());
            self.json
                .iter()
                .find(|(key, _)| asked.contains(key.as_str()))
                .map(|(_, value)| value.clone())
                .ok_or(FetchError::NotFound)
        }
        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            self.asked.lock().unwrap().push(url.to_owned());
            self.bytes.get(url).cloned().ok_or(FetchError::NotFound)
        }
    }

    fn worker(dir: &Path) -> (CoverWorker, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let http = ServedHttp {
            json: vec![
                (
                    "/search/shows".into(),
                    json!([{ "show": { "id": 1, "name": "Severance", "premiered": "2022-02-18",
                        "image": { "original": "https://fake/severance.jpg" } } }]),
                ),
                (
                    "/shows/1/episodes".into(),
                    json!([
                        { "season": 1, "number": 1, "name": "Good News About Hell", "airdate": "2022-02-18" },
                        { "season": 1, "number": 2, "name": "Half Loop", "airdate": "2022-02-18" }
                    ]),
                ),
            ],
            bytes: HashMap::from([(
                "https://fake/severance.jpg".to_owned(),
                sample_jpeg(680, 1000),
            )]),
            asked: asked.clone(),
        };
        let worker = CoverWorker::spawn(
            dir.to_owned(),
            Endpoints::all_at("https://fake"),
            Box::new(http),
            || {},
        );
        (worker, asked)
    }

    fn wait_for(worker: &CoverWorker, count: usize) -> Vec<CoverEvent> {
        let start = Instant::now();
        let mut events = Vec::new();
        while events.len() < count && start.elapsed() < Duration::from_secs(10) {
            events.extend(worker.poll());
            thread::sleep(Duration::from_millis(10));
        }
        events
    }

    fn show(title: &str) -> Query {
        Query {
            id: 3,
            kind: MediaKind::Show,
            title: title.into(),
            creator: String::new(),
            year: Some(2022),
            hint: None,
        }
    }

    #[test]
    fn finds_saves_and_loads_a_cover() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, _) = worker(dir.path());
        worker.send(Job::Find {
            query: show("Severance"),
            replace: false,
            user: false,
        });
        let events = wait_for(&worker, 1);
        let CoverEvent::Found { id, cover, .. } = &events[0] else {
            panic!("expected a cover")
        };
        assert_eq!(*id, 3);
        assert_eq!(cover.source, "TVmaze");
        assert!(dir.path().join(&cover.file).exists());
        assert_eq!(worker.pending(), 0);

        worker.send(Job::Load {
            file: cover.file.clone(),
        });
        let events = wait_for(&worker, 1);
        let CoverEvent::Loaded { image, .. } = &events[0] else {
            panic!("expected the image")
        };
        assert_eq!(image.resolution(), [300, 450]);
    }

    #[test]
    fn pictures_from_elsewhere_are_not_fetched() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let http = ServedHttp {
            json: vec![(
                "/search/shows".into(),
                json!([{ "show": { "id": 1, "name": "Severance", "premiered": "2022-02-18",
                    "image": { "original": "https://router.example/reboot" } } }]),
            )],
            bytes: HashMap::from([(
                "https://router.example/reboot".to_owned(),
                sample_jpeg(680, 1000),
            )]),
            asked: asked.clone(),
        };
        let worker = CoverWorker::spawn(
            dir.path().to_owned(),
            Endpoints::all_at("https://fake"),
            Box::new(http),
            || {},
        );
        worker.send(Job::Find {
            query: show("Severance"),
            replace: false,
            user: true,
        });
        let events = wait_for(&worker, 1);
        assert!(matches!(events[0], CoverEvent::NotFound { .. }));
        let asked = asked.lock().unwrap();
        assert!(!asked.iter().any(|url| url.contains("router")), "{asked:?}");
    }

    #[test]
    fn reports_when_nothing_matches_well_enough() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, _) = worker(dir.path());
        worker.send(Job::Find {
            query: show("Completely Different"),
            replace: false,
            user: true,
        });
        let events = wait_for(&worker, 1);
        assert!(matches!(
            events[0],
            CoverEvent::NotFound { id: 3, user: true }
        ));
    }

    #[test]
    fn offers_choices_with_previews() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, _) = worker(dir.path());
        worker.send(Job::Choices {
            query: show("Severance"),
        });
        let events = wait_for(&worker, 1);
        let CoverEvent::Choices { choices, .. } = &events[0] else {
            panic!("expected choices")
        };
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].url, "https://fake/severance.jpg");
        assert_eq!(choices[0].preview.resolution(), [120, 180]);
    }

    #[test]
    fn downloads_a_picked_link_again_quietly_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, asked) = worker(dir.path());
        let url = "https://fake/severance.jpg".to_owned();
        worker.send(Job::UseUrl {
            id: 4,
            url: url.clone(),
            source: "TVmaze".into(),
            user: false,
            details: None,
        });
        worker.send(Job::UseUrl {
            id: 4,
            url: "https://fake/gone.jpg".into(),
            source: "TVmaze".into(),
            user: false,
            details: None,
        });
        let events = wait_for(&worker, 2);
        // A repair keeps the picked cover's name, source and link, and says nothing either way.
        let CoverEvent::Found {
            id: 4,
            cover,
            user: false,
            chosen: true,
            ..
        } = &events[0]
        else {
            panic!("expected a quiet, chosen cover")
        };
        assert_eq!(cover.file, imaging::file_name(4, &url));
        assert_eq!(
            (cover.source.as_str(), cover.url.as_deref()),
            ("TVmaze", Some(url.as_str()))
        );
        assert!(matches!(
            &events[1],
            CoverEvent::Failed {
                id: 4,
                user: false,
                ..
            }
        ));
        // Straight to the image: no search.
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .all(|request| request.ends_with(".jpg"))
        );
    }

    #[test]
    fn background_jobs_wait_behind_ones_someone_is_waiting_for() {
        let background = Job::UseUrl {
            id: 1,
            url: String::new(),
            source: String::new(),
            user: false,
            details: None,
        };
        let picked = Job::UseUrl {
            id: 1,
            url: String::new(),
            source: String::new(),
            user: true,
            details: None,
        };
        assert!(!background.is_urgent());
        assert!(picked.is_urgent());
        assert!(
            !Job::Find {
                query: show("Severance"),
                replace: false,
                user: false
            }
            .is_urgent()
        );
        assert!(
            Job::Choices {
                query: show("Severance")
            }
            .is_urgent()
        );
    }

    #[test]
    fn imports_a_local_file_and_rejects_non_images() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, _) = worker(dir.path());
        let picture = dir.path().join("picture.jpg");
        std::fs::write(&picture, sample_jpeg(500, 750)).unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "hello").unwrap();

        worker.send(Job::UseFile {
            id: 9,
            path: picture,
        });
        worker.send(Job::UseFile { id: 9, path: text });
        let events = wait_for(&worker, 2);
        assert!(
            matches!(&events[0], CoverEvent::Found { id: 9, user: true, cover, .. } if cover.source == "Your image" && cover.url.is_none())
        );
        assert!(matches!(
            &events[1],
            CoverEvent::Failed {
                id: 9,
                user: true,
                ..
            }
        ));
    }

    #[test]
    fn matches_carry_details_and_shows_lead_to_their_episodes() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, _) = worker(dir.path());
        worker.send(Job::Find {
            query: show("Severance"),
            replace: false,
            user: true,
        });
        let events = wait_for(&worker, 1);
        let CoverEvent::Found {
            details: Some(details),
            ..
        } = &events[0]
        else {
            panic!("expected a cover with details");
        };
        assert_eq!(
            (details.source, details.key.as_str()),
            (Source::TvMaze, "1")
        );
        assert_eq!(details.year, Some(2022));

        worker.send(Job::Episodes {
            id: 3,
            show: 1,
            user: true,
        });
        let events = wait_for(&worker, 1);
        let CoverEvent::Guide {
            id: 3,
            show: 1,
            guide: Ok(guide),
        } = &events[0]
        else {
            panic!("expected an episode guide");
        };
        assert_eq!(guide.episodes.len(), 2);
        assert_eq!(guide.episodes[1].name, "Half Loop");
    }
}
