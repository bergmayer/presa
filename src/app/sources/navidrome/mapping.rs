use super::Session;
use crate::library::catalog::{Album, Artist, GenreTag, Playlist};
use crate::library::track::TrackOrigin;
use crate::library::track::{Media, MediaPart, Track};
use crate::navidrome::models as n;

pub(super) fn clean(s: String) -> String {
    match crate::util::sanitize_display_text(&s) {
        std::borrow::Cow::Borrowed(_) => s,
        std::borrow::Cow::Owned(cleaned) => cleaned,
    }
}
impl Session {
    pub fn artist(&self, a: n::Artist) -> Artist {
        Artist {
            music_brainz_id: a.music_brainz_id,
            rating_key: self.key(&a.id),
            key: self.key(&a.id),
            title: clean(a.name),
            thumb: a.cover_art.map(|s| self.key(&s)),
            ..Default::default()
        }
    }
    pub fn album(&self, a: n::Album) -> Album {
        let mut seen = std::collections::HashSet::new();
        let names: Vec<_> = if a.genres.is_empty() {
            a.genre.into_iter().collect()
        } else {
            a.genres.into_iter().map(|g| g.name).collect()
        };
        let genres: Vec<_> = names
            .into_iter()
            .map(|s| clean(s).trim().to_owned())
            .filter(|s| !s.is_empty() && seen.insert(s.clone()))
            .map(|tag| GenreTag {
                tag,
                ..Default::default()
            })
            .collect();
        Album {
            subtype: (a.is_compilation
                || a.release_types
                    .iter()
                    .any(|kind| kind.eq_ignore_ascii_case("compilation")))
            .then(|| "compilation".to_owned()),
            mood: a
                .moods
                .into_iter()
                .map(|tag| GenreTag {
                    tag: clean(tag),
                    ..Default::default()
                })
                .collect(),
            originally_available_at: a
                .original_release_date
                .or(a.release_date)
                .and_then(|d| Some(format!("{:04}-{:02}-{:02}", d.year?, d.month?, d.day?))),
            rating_key: self.key(&a.id),
            key: self.key(&a.id),
            title: clean(a.name),
            parent_title: a.artist.map(clean),
            parent_rating_key: a.artist_id.map(|s| self.key(&s)),
            thumb: a.cover_art.map(|s| self.key(&s)),
            year: a.year,
            leaf_count: a.song_count,
            duration: a.duration.map(|s| s.saturating_mul(1000)),
            genre: genres,
            ..Default::default()
        }
    }
    pub fn track(&self, t: n::Song) -> Track {
        let mut seen = std::collections::HashSet::new();
        let genres = t
            .genres
            .iter()
            .map(|g| g.name.clone())
            .chain(t.genre.clone())
            .map(|name| clean(name).trim().to_owned())
            .filter(|name| !name.is_empty() && seen.insert(name.clone()))
            .collect();
        let mut performers: Vec<_> = t
            .artists
            .into_iter()
            .map(|a| clean(a.name))
            .filter(|name| !name.trim().is_empty())
            .collect();
        let artist = t
            .artist
            .filter(|s| !s.trim().is_empty())
            .or_else(|| (!performers.is_empty()).then(|| performers.join("; ")));
        let album_artist = t
            .album_artist
            .filter(|s| !s.trim().is_empty())
            .or_else(|| t.display_album_artist.filter(|s| !s.trim().is_empty()))
            .or_else(|| {
                let names: Vec<_> = t
                    .album_artists
                    .iter()
                    .map(|artist| artist.name.trim())
                    .filter(|name| !name.is_empty())
                    .collect();
                (!names.is_empty()).then(|| names.join("; "))
            });
        let joint_artists = if performers.len() > 1
            && artist.as_deref().is_some_and(|display| {
                !display.trim().is_empty()
                    && performers
                        .iter()
                        .all(|name| !name.eq_ignore_ascii_case(display.trim()))
            }) {
            std::mem::take(&mut performers)
        } else {
            Vec::new()
        };
        Track {
            view_count: t.play_count,
            parent_index: t.disc_number,
            origin: TrackOrigin::Navidrome {
                source_id: self.source.id.clone(),
                song_id: t.id.clone(),
            },
            rating_key: self.key(&t.id),
            title: clean(t.title),
            genres,
            parent_title: t.album.map(clean),
            parent_rating_key: t.album_id.map(|s| self.key(&s)),
            grandparent_title: album_artist.map(clean),
            grandparent_rating_key: t.artist_id.map(|s| self.key(&s)),
            joint_artists,
            credited_artists: performers
                .into_iter()
                .chain(
                    t.contributors
                        .into_iter()
                        .filter(|c| {
                            c.role.eq_ignore_ascii_case("remixer")
                                || c.role.eq_ignore_ascii_case("performer")
                        })
                        .map(|c| c.artist.name),
                )
                .filter(|name| Some(name) != artist.as_ref())
                .map(clean)
                .collect(),
            original_title: artist.map(clean),
            thumb: t.cover_art.map(|s| self.key(&s)),
            index: t.track,
            year: t.year,
            duration: t.duration.map(|s| s.saturating_mul(1000)),
            media: vec![Media {
                container: t.suffix.clone(),
                audio_codec: t.suffix,
                bitrate: t.bit_rate,
                part: vec![MediaPart {
                    file: t.path,
                    size: t.size,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    pub fn playlist(&self, p: n::Playlist) -> Playlist {
        Playlist {
            rating_key: self.key(&p.id),
            key: self.key(&p.id),
            title: clean(p.name),
            playlist_type: "audio".into(),
            composite: p.cover_art.map(|s| self.key(&s)),
            duration: p.duration.map(|s| s.saturating_mul(1000)),
            leaf_count: p.song_count,
            added_at: p.created.as_deref().and_then(timestamp),
            updated_at: p.changed.as_deref().and_then(timestamp),
            smart: false,
        }
    }
}

fn timestamp(value: &str) -> Option<i64> {
    time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|date| date.unix_timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playlist_changes_retain_server_revision_without_requiring_a_size_change() {
        let source = crate::navidrome::Source {
            id: "fixture".into(),
            name: "Fixture".into(),
            url: "http://127.0.0.1:1".into(),
            username: "fixture".into(),
            libraries: vec![],
        };
        let session = Session {
            client: crate::navidrome::Client::new(&source, "fixture".into(), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let first: n::Playlist = serde_json::from_value(serde_json::json!({"id":"list","name":"List","songCount":2,"changed":"2026-11-17T12:00:00Z"})).unwrap();
        let second: n::Playlist = serde_json::from_value(serde_json::json!({"id":"list","name":"List","songCount":2,"changed":"2026-11-17T12:01:00Z"})).unwrap();
        let (first, second) = (session.playlist(first), session.playlist(second));
        assert_eq!(first.leaf_count, second.leaf_count);
        assert_eq!(second.updated_at.unwrap() - first.updated_at.unwrap(), 60);
    }
}
