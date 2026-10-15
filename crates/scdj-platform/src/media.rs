//! OS media controls: media keys and the "now playing" widget of the desktop (on Linux
//! MPRIS, so the shell, KDE Connect and `playerctl` can show and control playback).
//!
//! The application describes what plays with [`NowPlaying`] and [`MediaState`], and gets
//! the user's requests as [`MediaEvent`]s through the handler given to
//! [`system_media_controls`].

use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("media controls are not supported on this platform")]
    Unsupported,
    #[error("media controls are not available: {0}")]
    Unavailable(String),
}

/// What is playing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub duration: Option<Duration>,
    /// A `file://` path or a remote URL.
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaState {
    Stopped,
    Paused { position: Duration },
    Playing { position: Duration },
}

/// A request from the OS (media keys, the shell's media widget, `playerctl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaEvent {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    /// Jump forward (positive) or backward (negative) by this many microseconds.
    SeekBy(i64),
    /// Jump to this position.
    SetPosition(Duration),
    /// Bring the application window to the front.
    Raise,
}

/// Publishes playback to the OS. Calls may block briefly (D-Bus), so don't hold locks
/// across them that the handler needs.
pub trait MediaControls: Send {
    fn set_now_playing(&mut self, now_playing: NowPlaying) -> Result<(), MediaError>;
    fn set_state(&mut self, state: MediaState) -> Result<(), MediaError>;
    /// Nothing is playing any more.
    fn clear(&mut self) -> Result<(), MediaError>;
}

/// Media controls for this OS. `app_id` is the D-Bus name suffix (letters, digits,
/// underscores), `display_name` what the desktop shows. `handler` is called on another
/// thread for every request.
pub fn system_media_controls(
    app_id: &str,
    display_name: &str,
    handler: impl Fn(MediaEvent) + Send + 'static,
) -> Result<Box<dyn MediaControls>, MediaError> {
    #[cfg(target_os = "linux")]
    return linux::Mpris::new(app_id, display_name, handler)
        .map(|controls| Box::new(controls) as Box<dyn MediaControls>);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app_id, display_name, handler);
        Err(MediaError::Unsupported)
    }
}

/// Controls that do nothing, for tests and headless runs.
#[derive(Debug, Default)]
pub struct NoMediaControls;

impl MediaControls for NoMediaControls {
    fn set_now_playing(&mut self, _: NowPlaying) -> Result<(), MediaError> {
        Ok(())
    }
    fn set_state(&mut self, _: MediaState) -> Result<(), MediaError> {
        Ok(())
    }
    fn clear(&mut self) -> Result<(), MediaError> {
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::time::Duration;

    use souvlaki::{
        MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
        SeekDirection,
    };
    use tracing::debug;

    use super::{MediaControls, MediaError, MediaEvent, MediaState, NowPlaying};

    /// MPRIS through souvlaki's zbus backend.
    pub(super) struct Mpris {
        controls: souvlaki::MediaControls,
    }

    fn unavailable(e: souvlaki::Error) -> MediaError {
        MediaError::Unavailable(e.to_string())
    }

    /// souvlaki connects to D-Bus on a thread of its own and panics there when that fails,
    /// so check beforehand that a session bus exists and our name is free.
    fn probe(app_id: &str) -> Result<(), MediaError> {
        let fail = |e: &dyn std::fmt::Display| MediaError::Unavailable(e.to_string());
        let connection = zbus::blocking::Connection::session().map_err(|e| fail(&e))?;
        let name = format!("org.mpris.MediaPlayer2.{app_id}");
        let bus_name = zbus::names::BusName::try_from(name.as_str()).map_err(|e| fail(&e))?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&connection).map_err(|e| fail(&e))?;
        let owned = dbus.name_has_owner(bus_name).map_err(|e| fail(&e))?;
        if owned {
            return Err(MediaError::Unavailable(format!(
                "{name} is already owned (another instance?)"
            )));
        }
        Ok(())
    }

    impl Mpris {
        pub(super) fn new(
            app_id: &str,
            display_name: &str,
            handler: impl Fn(MediaEvent) + Send + 'static,
        ) -> Result<Self, MediaError> {
            probe(app_id)?;
            let mut controls = souvlaki::MediaControls::new(PlatformConfig {
                display_name,
                dbus_name: app_id,
                hwnd: None,
            })
            .map_err(unavailable)?;
            controls
                .attach(move |event| match convert(event.clone()) {
                    Some(event) => handler(event),
                    None => debug!(?event, "ignoring a media control event"),
                })
                .map_err(unavailable)?;
            Ok(Self { controls })
        }
    }

    /// Our event for souvlaki's; `None` for the ones we don't handle.
    fn convert(event: MediaControlEvent) -> Option<MediaEvent> {
        let signed = |direction: SeekDirection, by: Duration| {
            let micros = i64::try_from(by.as_micros()).unwrap_or(i64::MAX);
            match direction {
                SeekDirection::Forward => micros,
                SeekDirection::Backward => -micros,
            }
        };
        Some(match event {
            MediaControlEvent::Play => MediaEvent::Play,
            MediaControlEvent::Pause => MediaEvent::Pause,
            MediaControlEvent::Toggle => MediaEvent::Toggle,
            MediaControlEvent::Stop => MediaEvent::Stop,
            MediaControlEvent::Next => MediaEvent::Next,
            MediaControlEvent::Previous => MediaEvent::Previous,
            // No amount given: the usual 10 seconds.
            MediaControlEvent::Seek(direction) => {
                MediaEvent::SeekBy(signed(direction, Duration::from_secs(10)))
            }
            MediaControlEvent::SeekBy(direction, by) => MediaEvent::SeekBy(signed(direction, by)),
            MediaControlEvent::SetPosition(MediaPosition(position)) => {
                MediaEvent::SetPosition(position)
            }
            MediaControlEvent::Raise => MediaEvent::Raise,
            MediaControlEvent::SetVolume(_)
            | MediaControlEvent::OpenUri(_)
            | MediaControlEvent::Quit => return None,
        })
    }

    impl MediaControls for Mpris {
        fn set_now_playing(&mut self, now_playing: NowPlaying) -> Result<(), MediaError> {
            self.controls
                .set_metadata(MediaMetadata {
                    title: Some(&now_playing.title),
                    artist: Some(&now_playing.artist),
                    album: None,
                    cover_url: now_playing.cover_url.as_deref(),
                    duration: now_playing.duration,
                })
                .map_err(unavailable)
        }

        fn set_state(&mut self, state: MediaState) -> Result<(), MediaError> {
            let progress = |position| Some(MediaPosition(position));
            let playback = match state {
                MediaState::Stopped => MediaPlayback::Stopped,
                MediaState::Paused { position } => MediaPlayback::Paused {
                    progress: progress(position),
                },
                MediaState::Playing { position } => MediaPlayback::Playing {
                    progress: progress(position),
                },
            };
            self.controls.set_playback(playback).map_err(unavailable)
        }

        fn clear(&mut self) -> Result<(), MediaError> {
            self.set_state(MediaState::Stopped)?;
            self.controls
                .set_metadata(MediaMetadata::default())
                .map_err(unavailable)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn converts_events() {
            assert_eq!(convert(MediaControlEvent::Toggle), Some(MediaEvent::Toggle));
            assert_eq!(
                convert(MediaControlEvent::SeekBy(
                    SeekDirection::Backward,
                    Duration::from_secs(5)
                )),
                Some(MediaEvent::SeekBy(-5_000_000))
            );
            assert_eq!(
                convert(MediaControlEvent::Seek(SeekDirection::Forward)),
                Some(MediaEvent::SeekBy(10_000_000))
            );
            assert_eq!(
                convert(MediaControlEvent::SetPosition(MediaPosition(
                    Duration::from_secs(3)
                ))),
                Some(MediaEvent::SetPosition(Duration::from_secs(3)))
            );
            assert_eq!(convert(MediaControlEvent::Quit), None);
        }
    }
}
