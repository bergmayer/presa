//! Catalog-derived compilation browsing. No provider calls or independent task state.

use std::collections::{HashMap, HashSet};

use super::artist_alias_service::{build_artist_lookup, compute_aliases, normalize_artist_name};
use crate::library::models::{Album, Artist, Track};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TrackCredit {
    pub rating_key: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CompilationIndex {
    pub albums: Vec<Album>,
    /// Album excerpts mapped to the complete release after matching song identities.
    #[serde(default)]
    pub complete_releases: HashMap<String, String>,
    /// Provider album records that jointly contain an explicitly named compilation.
    #[serde(default)]
    pub release_members: HashMap<String, Vec<String>>,
    /// Artists with compilation appearances but no ordinary albums.
    pub artist_keys: HashSet<String>,
    /// Artists with guest credits and no ordinary release of their own.
    #[serde(default)]
    pub guest_only_keys: HashSet<String>,
    pub artist_map: HashMap<String, Vec<String>>,
    /// Ordinary albums on which the artist has a track credit but is not the album owner.
    #[serde(default)]
    pub guest_albums: HashMap<String, HashSet<String>>,
    /// Additional recording credits, keyed by track and independent of album ownership.
    #[serde(default)]
    pub track_credits: HashMap<String, Vec<TrackCredit>>,
    pub single_artist: HashMap<String, Vec<Album>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ArtistIndex {
    #[serde(default)]
    pub joint_artist_names: HashSet<String>,
    pub compilations: CompilationIndex,
    pub track_artists: Vec<Artist>,
    pub aliases: HashMap<String, HashSet<String>>,
    pub album_display: HashMap<String, String>,
}

pub(crate) fn performer_key(name: &str) -> String {
    format!("track_artist:{}", name.to_lowercase())
}

fn has_multiple_artists(track: &Track) -> bool {
    !track.joint_artists.is_empty()
        || track
            .track_artist()
            .split(';')
            .filter(|name| !name.trim().is_empty())
            .take(2)
            .count()
            == 2
}

/// Structured credits take precedence over a composite display name. A semicolon
/// separates names within either representation. Punctuation within a name is literal.
pub(crate) fn recording_credits(track: &Track) -> impl Iterator<Item = &str> {
    let primary = track.track_artist().trim();
    track
        .joint_artists
        .is_empty()
        .then_some(primary)
        .into_iter()
        .chain(track.joint_artists.iter().map(String::as_str))
        .chain(
            track
                .credited_artists
                .iter()
                .map(String::as_str)
                .filter(move |credit| {
                    track.joint_artists.is_empty() || !credit.eq_ignore_ascii_case(primary)
                }),
        )
        .flat_map(|credit| credit.split(';'))
        .map(str::trim)
        .filter(|name| {
            !name.is_empty()
                && !["Unknown Artist", "Various Artists", "Various"]
                    .iter()
                    .any(|p| name.eq_ignore_ascii_case(p))
        })
}

fn performer_name(track: &Track) -> Option<&str> {
    track
        .original_title
        .as_deref()
        .map(str::trim)
        .filter(|name| {
            !name.is_empty()
                && !["Unknown Artist", "Various Artists", "Various"]
                    .iter()
                    .any(|placeholder| name.eq_ignore_ascii_case(placeholder))
        })
}

pub(crate) fn credited_to_album_artist(performer: &str, album_artist: &str) -> bool {
    let performer = performer.to_lowercase();
    normalize_artist_name(&performer) == album_artist
        || [" with ", " featuring ", " feat. ", " ft. "]
            .into_iter()
            .any(|marker| {
                performer.split_once(marker).is_some_and(|(lead, guests)| {
                    !guests.trim().is_empty() && normalize_artist_name(lead) == album_artist
                })
            })
}

fn song_identity(track: &Track) -> Option<(String, String)> {
    let performer = performer_name(track)?.to_lowercase();
    let title = track.title.trim().to_lowercase();
    let prefix = format!("{performer} - ");
    let title = title.strip_prefix(&prefix).unwrap_or(&title);
    Some((
        normalize_artist_name(&performer),
        normalize_artist_name(title),
    ))
}

/// Put a release assembled from multiple server records in browsing order.
pub(crate) fn order_release_tracks(tracks: &mut Vec<Track>) {
    tracks.sort_by(|a, b| {
        fn order(track: &Track) -> (u32, u32, &str, &str) {
            (
                track.parent_index.unwrap_or(1),
                track.index.unwrap_or(u32::MAX),
                &track.title,
                &track.rating_key,
            )
        }
        order(a).cmp(&order(b))
    });
    let mut seen = HashSet::new();
    tracks.retain(|track| seen.insert(track.rating_key.clone()));
}

impl CompilationIndex {
    pub fn excluded_artist(&self, key: &str) -> bool {
        self.artist_keys.contains(key) || self.guest_only_keys.contains(key)
    }
    pub fn excluded_artists(&self) -> HashSet<String> {
        &self.artist_keys | &self.guest_only_keys
    }

    pub(crate) fn canonical_album<'a>(&'a self, key: &'a str) -> &'a str {
        self.complete_releases.get(key).map_or(key, String::as_str)
    }

    /// An excerpt can point to a larger release without contributing files
    /// to it. Previously downloaded excerpt files keep their own group.
    pub(crate) fn stored_album_group<'a>(&'a self, key: &'a str) -> &'a str {
        let canonical = self.canonical_album(key);
        if canonical != key
            && self
                .release_members
                .get(canonical)
                .is_some_and(|members| members.iter().any(|member| member == key))
        {
            canonical
        } else {
            key
        }
    }

    /// Provider records whose tracks make up the browsable release.
    pub(crate) fn album_keys<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + Clone {
        let canonical = self.canonical_album(key);
        let members = self.release_members.get(canonical);
        members
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(members.is_none().then_some(canonical))
    }

    /// A Downloads view may contain just the saved subset of a member album.
    /// In that view positive catalog counts are needed to establish completion.
    pub(crate) fn release_listing_complete(
        &self,
        key: &str,
        tracks: &[Track],
        albums: &[Album],
        require_counts: bool,
    ) -> bool {
        let Some(members) = self.release_members.get(key) else {
            let count = albums
                .iter()
                .find(|album| album.rating_key == key)
                .and_then(|album| album.leaf_count)
                .filter(|&n| n > 0);
            return !tracks.is_empty()
                && count.map_or(!require_counts, |n| tracks.len() >= n as usize);
        };
        let mut counts: HashMap<&str, (usize, Option<u32>)> = members
            .iter()
            .map(|key| (key.as_str(), (0, None)))
            .collect();
        for track in tracks {
            let Some((listed, _)) = track
                .parent_rating_key
                .as_deref()
                .and_then(|k| counts.get_mut(k))
            else {
                return false;
            };
            *listed += 1;
        }
        for album in albums {
            if let Some((_, expected)) = counts.get_mut(album.rating_key.as_str()) {
                *expected = album.leaf_count;
            }
        }
        !tracks.is_empty()
            && counts.values().all(|(listed, expected)| {
                expected.map_or(!require_counts && *listed > 0, |n| *listed >= n as usize)
            })
    }

    pub fn artist_label<'a>(&self, track: &'a Track) -> std::borrow::Cow<'a, str> {
        let primary = track.track_artist();
        let Some(credits) = self.track_credits.get(&track.rating_key) else {
            return primary.into();
        };
        let mut label = primary.to_owned();
        for artist in credits {
            if !track
                .joint_artists
                .iter()
                .flat_map(|a| a.split(';'))
                .any(|a| a.trim().eq_ignore_ascii_case(&artist.title))
                && !primary
                    .split(';')
                    .any(|name| name.trim().eq_ignore_ascii_case(&artist.title))
                && !explicit_recording_names(primary)
                    .any(|name| recording_name(&artist.title) == Some(name))
            {
                label.push_str(", ");
                label.push_str(&artist.title);
            }
        }
        label.into()
    }
}

// Solo recording names documented at musicbrainz.org/artist/79a09151-f6cc-48f9-9907-3fdd0b68373f.
// The catalog's inferred aliases can also include artists whose songs James remixed.
const JAMES: &str = "Richard D. James";
const RECORDING_NAMES: &[&str] = &[
    JAMES,
    "AFX",
    "Aphex Twin",
    "Blue Calx",
    "Bradley Strider",
    "Caustic Window",
    "GAK",
    "Phonic Boy on Dope",
    "Polygon Window",
    "Power-Pill",
    "Q-Chastic",
    "Smojphace",
    "Soit-P.P.",
    "The Dice Man",
    "The Tuss",
    "user18081971",
    "user48736353001",
];

fn recording_name(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.eq_ignore_ascii_case("The Aphex Twin") {
        return Some("Aphex Twin");
    }
    RECORDING_NAMES
        .iter()
        .copied()
        .find(|alias| name.eq_ignore_ascii_case(alias))
}

// Some older catalogs expose featured performers only in the single display credit.
fn explicit_recording_names(credit: &str) -> impl Iterator<Item = &'static str> + '_ {
    // Split only on explicit artist-credit separators, leaving ordinary band names intact.
    credit
        .split(';')
        .flat_map(|part| {
            let separator = part.match_indices(' ').find_map(|(i, _)| {
                [" feat. ", " ft. ", " featuring ", " with "]
                    .iter()
                    .find_map(|sep| {
                        part.get(i..i + sep.len())
                            .filter(|s| s.eq_ignore_ascii_case(sep))
                            .map(|_| (i, sep.len()))
                    })
            });
            let (lead, guest) = separator.map_or((part, None), |(i, len)| {
                (&part[..i], Some(&part[i + len..]))
            });
            std::iter::once(lead).chain(guest)
        })
        .filter_map(recording_name)
}

fn remix_credit(version: &str) -> Option<&'static str> {
    let version = version.trim().to_ascii_lowercase();
    if let Some(name) = version
        .strip_prefix("remix by ")
        .or_else(|| version.strip_prefix("mix by "))
    {
        return recording_name(name);
    }
    let (name, role) = version.rsplit_once(' ')?;
    if !matches!(role, "mix" | "remix") {
        return None;
    }
    recording_name(name).or_else(|| {
        name.strip_suffix(" fast")
            .or_else(|| name.strip_suffix(" slow"))
            .and_then(recording_name)
    })
}

impl ArtistIndex {
    pub fn build(artists: &[Artist], albums: &[Album], tracks: &[Track]) -> Self {
        let (aliases, album_display) = compute_aliases(tracks, albums);
        let mut result = Self {
            aliases,
            album_display,
            ..Self::default()
        };
        let by_key: HashMap<_, _> = artists.iter().map(|a| (a.rating_key.as_str(), a)).collect();
        let mut performers = HashMap::new();
        let mut album_tracks: HashMap<&str, Vec<&Track>> = albums
            .iter()
            .filter(|album| album.is_compilation_candidate())
            .map(|album| (album.rating_key.as_str(), Vec::new()))
            .collect();
        let by_album: HashMap<_, _> = albums
            .iter()
            .map(|album| (album.rating_key.as_str(), album))
            .collect();
        result.joint_artist_names = tracks
            .iter()
            .filter(|t| has_multiple_artists(t))
            .map(|t| normalize_artist_name(t.track_artist()))
            .collect();
        // A structured display credit on one song cannot redefine a literal artist elsewhere.
        for name in albums
            .iter()
            .map(Album::artist_name)
            .chain(
                tracks
                    .iter()
                    .filter(|t| !has_multiple_artists(t))
                    .map(Track::track_artist),
            )
            .chain(tracks.iter().flat_map(|t| {
                t.joint_artists
                    .iter()
                    .chain(&t.credited_artists)
                    .flat_map(|name| name.split(';'))
            }))
        {
            result
                .joint_artist_names
                .remove(&normalize_artist_name(name));
        }
        result.aliases.retain(|_, names| {
            names.retain(|n| {
                !result
                    .joint_artist_names
                    .contains(&normalize_artist_name(n))
            });
            !names.is_empty()
        });
        // A uniform track credit can be a search alias for the album owner while
        // still identifying a distinct performer with a separate discography.
        let mut lookup = build_artist_lookup(artists, &HashMap::new());
        for track in tracks {
            if let Some(tracks) = track
                .parent_rating_key
                .as_deref()
                .and_then(|key| album_tracks.get_mut(key))
            {
                tracks.push(track);
            }
            let split = has_multiple_artists(track);
            let mut seen = HashSet::new();
            for name in
                recording_credits(track).filter(|name| seen.insert(normalize_artist_name(name)))
            {
                let normalized = normalize_artist_name(name);
                let key = lookup.entry(normalized).or_insert_with(|| {
                    // A track's provider ID can refer to an album artist or the first
                    // credited performer. Never reuse it for a different name.
                    performer_key(name)
                });
                if let Some(album) = track
                    .parent_rating_key
                    .as_deref()
                    .and_then(|id| by_album.get(id))
                    && (performer_name(track).is_some()
                        || split
                        || !track.credited_artists.is_empty())
                    && normalize_artist_name(name) != normalize_artist_name(album.artist_name())
                {
                    result
                        .compilations
                        .guest_albums
                        .entry(key.clone())
                        .or_default()
                        .insert(album.rating_key.clone());
                }
                if split || !name.eq_ignore_ascii_case(track.track_artist().trim()) {
                    result
                        .compilations
                        .track_credits
                        .entry(track.rating_key.clone())
                        .or_default()
                        .push(TrackCredit {
                            rating_key: key.clone(),
                            title: name.into(),
                        });
                }
                performers.entry(key.clone()).or_insert_with(|| {
                    by_key
                        .get(key.as_str())
                        .map(|a| (*a).clone())
                        .unwrap_or_else(|| Artist {
                            rating_key: key.clone(),
                            title: name.to_owned(),
                            ..Artist::default()
                        })
                });
            }
        }
        // A split release is recognized by both its title and contained songs;
        // unrelated collections with a common title remain independent albums.
        let mut compilation_songs: HashMap<String, HashSet<(String, String)>> = HashMap::new();
        for album in albums
            .iter()
            .filter(|album| album.is_compilation_candidate())
        {
            let album_artist = normalize_artist_name(album.artist_name());
            if let Some(tracks) = album_tracks
                .get(album.rating_key.as_str())
                .filter(|tracks| {
                    tracks
                        .iter()
                        .filter_map(|track| performer_name(track))
                        .map(|name| {
                            if credited_to_album_artist(name, &album_artist) {
                                album_artist.clone()
                            } else {
                                normalize_artist_name(name)
                            }
                        })
                        .collect::<HashSet<_>>()
                        .len()
                        > 1
                })
            {
                compilation_songs
                    .entry(album.title.trim().to_lowercase())
                    .or_default()
                    .extend(tracks.iter().filter_map(|track| song_identity(track)));
            }
        }
        let mut releases: HashMap<String, Vec<&Album>> = HashMap::new();
        for album in albums
            .iter()
            .filter(|album| album.is_compilation_candidate())
        {
            releases
                .entry(album.title.trim().to_lowercase())
                .or_default()
                .push(album);
        }
        for group in releases.values() {
            for excerpt in group {
                let Some(parts) = album_tracks
                    .get(excerpt.rating_key.as_str())
                    .filter(|parts| !parts.is_empty())
                else {
                    continue;
                };
                let canonical = group
                    .iter()
                    .filter(|candidate| {
                        album_tracks
                            .get(candidate.rating_key.as_str())
                            .is_some_and(|whole| {
                                whole.len() > parts.len()
                                    && parts.iter().all(|track| {
                                        song_identity(track).is_some_and(|identity| {
                                            whole.iter().any(|song| {
                                                song_identity(song).as_ref() == Some(&identity)
                                            })
                                        })
                                    })
                            })
                    })
                    .max_by_key(|candidate| {
                        album_tracks
                            .get(candidate.rating_key.as_str())
                            .map_or(0, Vec::len)
                    });
                if let Some(canonical) = canonical {
                    result
                        .compilations
                        .complete_releases
                        .insert(excerpt.rating_key.clone(), canonical.rating_key.clone());
                }
            }
        }
        for group in releases.values().filter(|group| group.len() > 1) {
            if !group.iter().all(|album| album.has_compilation_title()) {
                continue;
            }
            let years: HashSet<_> = group.iter().filter_map(|album| album.year).collect();
            if years.len() > 1 {
                continue;
            }
            let canonical = group
                .iter()
                .max_by_key(|album| {
                    (
                        matches!(
                            album.artist_name().trim().to_lowercase().as_str(),
                            "various artists" | "various"
                        ),
                        album.leaf_count.unwrap_or(0),
                        &album.rating_key,
                    )
                })
                .unwrap();
            let mut members: Vec<_> = group.iter().map(|album| album.rating_key.clone()).collect();
            members.sort();
            result
                .compilations
                .release_members
                .insert(canonical.rating_key.clone(), members);
            for album in group {
                if album.rating_key != canonical.rating_key {
                    result
                        .compilations
                        .complete_releases
                        .insert(album.rating_key.clone(), canonical.rating_key.clone());
                }
            }
        }
        let mut ordinary_owners = HashSet::new();
        for album in albums {
            // Guest credits alone do not make an album a compilation.
            if !album.is_compilation_candidate() {
                ordinary_owners.extend(album.parent_rating_key.iter().cloned());
                continue;
            }
            let tracks = album_tracks.get(album.rating_key.as_str());
            let mut names: HashSet<_> = tracks
                .into_iter()
                .flatten()
                .filter(|t| !has_multiple_artists(t))
                .filter_map(|t| performer_name(t))
                .map(normalize_artist_name)
                .collect();
            for track in tracks.into_iter().flatten() {
                names.extend(
                    result
                        .compilations
                        .track_credits
                        .get(&track.rating_key)
                        .into_iter()
                        .flatten()
                        .map(|c| normalize_artist_name(&c.title)),
                );
            }
            let complete = tracks.is_some_and(|tracks| {
                !tracks.is_empty()
                    && album
                        .leaf_count
                        .is_none_or(|count| count as usize == tracks.len())
                    && tracks.iter().all(|t| performer_name(t).is_some())
            });
            // A single cached performer does not establish a solo release:
            // Various Artists albums can contain only one song from that artist.
            // Reassign a collection only when its album credit agrees as well.
            let album_artist = normalize_artist_name(album.artist_name());
            let sole_artist = (!album.has_compilation_title()
                && complete
                && tracks.is_some_and(|tracks| {
                    tracks.iter().all(|track| {
                        performer_name(track).is_some_and(|performer| {
                            credited_to_album_artist(performer, &album_artist)
                        })
                    })
                }))
            .then(|| lookup.get(&album_artist))
            .flatten();
            if sole_artist.is_none()
                || compilation_songs
                    .get(&album.title.trim().to_lowercase())
                    .is_some_and(|songs| {
                        tracks.is_some_and(|tracks| {
                            !tracks.is_empty()
                                && tracks.iter().all(|track| {
                                    song_identity(track)
                                        .is_some_and(|identity| songs.contains(&identity))
                                })
                        })
                    })
            {
                result.compilations.albums.push(album.clone());
                if let Some(owner) = &album.parent_rating_key {
                    result.compilations.artist_keys.insert(owner.clone());
                }
                for name in names {
                    if let Some(key) = lookup.get(&name) {
                        result.compilations.artist_keys.insert(key.clone());
                        result
                            .compilations
                            .artist_map
                            .entry(key.clone())
                            .or_default()
                            .push(album.rating_key.clone());
                    }
                }
            } else if let Some(key) = sole_artist {
                let key = key.clone();
                result.album_display.insert(
                    album.rating_key.clone(),
                    tracks
                        .into_iter()
                        .flatten()
                        .filter_map(|track| performer_name(track))
                        .find(|name| normalize_artist_name(name) == album_artist)
                        .unwrap_or_else(|| album.artist_name().trim())
                        .to_owned(),
                );
                ordinary_owners.insert(key.clone());
                result
                    .compilations
                    .single_artist
                    .entry(key)
                    .or_default()
                    .push(album.clone());
                if let Some(owner) = &album.parent_rating_key {
                    result.compilations.artist_keys.insert(owner.clone());
                }
            }
        }
        let excluded: HashSet<_> = result
            .compilations
            .albums
            .iter()
            .map(|a| &a.rating_key)
            .collect();
        result.compilations.guest_albums.retain(|_, releases| {
            releases.retain(|key| !excluded.contains(key));
            !releases.is_empty()
        });
        let eligible: HashSet<_> = albums
            .iter()
            .filter(|a| {
                !excluded.contains(&a.rating_key) && recording_name(a.artist_name()).is_none()
            })
            .map(|a| a.rating_key.as_str())
            .collect();
        let named: HashMap<_, _> = artists
            .iter()
            .map(|a| (normalize_artist_name(&a.title), a))
            .collect();
        for track in tracks {
            let Some(album) = track
                .parent_rating_key
                .as_ref()
                .filter(|id| eligible.contains(id.as_str()))
            else {
                continue;
            };
            let names = track
                .original_title
                .as_deref()
                .into_iter()
                .chain(
                    track
                        .joint_artists
                        .iter()
                        .chain(&track.credited_artists)
                        .map(String::as_str),
                )
                .flat_map(explicit_recording_names)
                .chain(
                    track
                        .title
                        .rsplit_once(" - ")
                        .and_then(|(_, version)| remix_credit(version)),
                )
                .chain(
                    track
                        .title
                        .match_indices(['(', '['])
                        .filter_map(|(i, open)| {
                            track.title[i + 1..]
                                .split_once(if open == "(" { ')' } else { ']' })
                                .and_then(|(version, _)| remix_credit(version))
                        }),
                );
            for name in names.flat_map(|name| [name, JAMES]) {
                let artist = named
                    .get(&normalize_artist_name(name))
                    .copied()
                    .cloned()
                    .unwrap_or_else(|| Artist {
                        rating_key: performer_key(name),
                        title: name.into(),
                        ..Default::default()
                    });
                result
                    .compilations
                    .guest_albums
                    .entry(artist.rating_key.clone())
                    .or_default()
                    .insert(album.clone());
                performers
                    .entry(artist.rating_key.clone())
                    .or_insert_with(|| artist.clone());
                let credits = result
                    .compilations
                    .track_credits
                    .entry(track.rating_key.clone())
                    .or_default();
                if !credits.iter().any(|a| a.rating_key == artist.rating_key) {
                    credits.push(TrackCredit {
                        rating_key: artist.rating_key,
                        title: artist.title,
                    });
                }
            }
        }
        result.track_artists = performers.into_values().collect();
        result
            .track_artists
            .sort_by_cached_key(|a| normalize_artist_name(&a.title));

        result.compilations.guest_only_keys = result
            .compilations
            .guest_albums
            .keys()
            .filter(|key| !ordinary_owners.contains(*key))
            .cloned()
            .collect();
        result.compilations.artist_keys.retain(|key| {
            !ordinary_owners.contains(key) && !result.compilations.guest_albums.contains_key(key)
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artist(name: &str) -> Artist {
        Artist {
            rating_key: name.into(),
            title: name.into(),
            ..Default::default()
        }
    }
    fn album(key: &str, owner: &str, compilation: bool, count: u32) -> Album {
        Album {
            rating_key: key.into(),
            parent_rating_key: Some(owner.into()),
            parent_title: Some(owner.into()),
            leaf_count: Some(count),
            subtype: compilation.then(|| "compilation".into()),
            ..Default::default()
        }
    }
    fn track(album: &str, name: &str) -> Track {
        Track {
            parent_rating_key: Some(album.into()),
            original_title: Some(name.into()),
            ..Default::default()
        }
    }

    #[test]
    fn album_owner_and_joint_performers_have_independent_discographies() {
        for (comp_credit, remix_credit) in [
            (
                "Richard D. James; Polygon Window",
                "Richard D. James; Aphex Twin",
            ),
            (
                "Polygon Window; Richard D. James",
                "Aphex Twin; Richard D. James",
            ),
        ] {
            let mut unowned = album("unowned", "", false, 1);
            unowned.parent_title = None;
            unowned.parent_rating_key = None;
            let albums = [
                album("own", JAMES, false, 1),
                album("collection", "Various Artists", false, 2),
                album("remixes", "Host", false, 2),
                unowned,
            ];
            let tracks: Vec<_> = [
                ("own", "AFX"),
                ("collection", comp_credit),
                ("collection", "Other"),
                ("remixes", "Host"),
                ("remixes", remix_credit),
                ("unowned", remix_credit),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (key, name))| Track {
                rating_key: i.to_string(),
                ..track(key, name)
            })
            .collect();
            let index = ArtistIndex::build(&[artist(JAMES), artist("Host")], &albums, &tracks);
            let credits = &index.compilations;
            assert_eq!(credits.artist_map[JAMES], ["collection"]);
            assert_eq!(
                credits.artist_map[&performer_key("Polygon Window")],
                ["collection"]
            );
            for key in [JAMES.to_owned(), performer_key("Aphex Twin")] {
                assert_eq!(
                    credits.guest_albums[&key],
                    HashSet::from(["remixes".into(), "unowned".into()])
                );
            }
            // The sole track artist on James's own album still gets a separate page.
            assert!(credits.guest_albums[&performer_key("AFX")].contains("own"));
            assert!(!credits.guest_only_keys.contains(JAMES));
            assert!(credits.guest_only_keys.contains(&performer_key("AFX")));
            assert!(!credits.artist_keys.contains(JAMES));
            assert!(!credits.guest_albums.contains_key("Host"));
        }
    }

    #[test]
    fn joint_track_credit_indexes_both_artists_and_preserves_band_names() {
        let albums = [
            album("blue", "!!!", false, 2),
            album("band", "Belle & Sebastian", false, 1),
        ];
        let mut joint = track("blue", "!!! & Meah Pace");
        joint.rating_key = "panama".into();
        joint.joint_artists = vec!["!!!".into(), "Meah Pace".into()];
        let mut solo = track("blue", "Meah Pace");
        solo.rating_key = "solo".into();
        let artists = [
            artist("!!!"),
            artist("!!! & Meah Pace"),
            artist("Belle & Sebastian"),
        ];
        let result = ArtistIndex::build(
            &artists,
            &albums,
            &[joint.clone(), solo, track("band", "Belle & Sebastian")],
        );
        assert_eq!(
            result.joint_artist_names,
            HashSet::from(["!!! & meah pace".into()])
        );
        assert_eq!(
            result.compilations.guest_albums[&performer_key("Meah Pace")],
            HashSet::from(["blue".into()])
        );
        assert_eq!(
            result.compilations.track_credits["panama"]
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            ["!!!", "Meah Pace"]
        );
        assert_eq!(result.compilations.artist_label(&joint), "!!! & Meah Pace");
        assert!(
            result
                .track_artists
                .iter()
                .all(|a| a.title != "!!! & Meah Pace")
        );
    }
    #[test]
    fn semicolon_track_credit_lists_the_album_under_each_artist() {
        let mut joint = track("release", "Neil Young; Crazy Horse");
        joint.rating_key = "song".into();
        let index = ArtistIndex::build(
            &[
                artist("Neil Young"),
                artist("Crazy Horse"),
                artist("Neil Young & Crazy Horse"),
            ],
            &[album("release", "Neil Young & Crazy Horse", false, 1)],
            &[joint],
        );
        for key in ["Neil Young", "Crazy Horse"] {
            assert!(index.compilations.guest_albums[key].contains("release"));
        }
        assert!(
            !index
                .joint_artist_names
                .contains("neil young & crazy horse")
        );
    }

    #[test]
    fn literal_ampersand_credit_survives_a_matching_structured_display_credit() {
        let mut literal = track("first", "AFX & Guest");
        literal.rating_key = "one".into();
        let mut structured = track("second", "AFX & Guest");
        structured.rating_key = "two".into();
        structured.joint_artists = vec!["AFX".into(), "Guest".into()];
        let index = ArtistIndex::build(
            &[artist("AFX"), artist("Guest"), artist("AFX & Guest")],
            &[
                album("first", "Guest", false, 1),
                album("second", "Guest", false, 1),
            ],
            &[literal, structured],
        );
        assert!(!index.joint_artist_names.contains("afx & guest"));
        assert!(!index.compilations.track_credits.contains_key("one"));
        assert!(index.compilations.guest_albums["AFX"].contains("second"));
        assert!(!index.compilations.guest_albums["AFX"].contains("first"));
    }
    #[test]
    fn joint_album_credit_and_structured_band_credit_preserve_performer_boundaries() {
        let albums = [
            album("duet", "A & B", false, 2),
            album("guest", "A", false, 1),
        ];
        let mut joint = track("guest", "A feat. Belle & Sebastian");
        joint.rating_key = "feat".into();
        joint.joint_artists = vec!["A".into(), "Belle & Sebastian".into()];
        let index = ArtistIndex::build(
            &[artist("A"), artist("B"), artist("A & B")],
            &albums,
            &[track("duet", "A"), track("duet", "B"), joint.clone()],
        );
        for key in ["A", "B"] {
            assert!(index.compilations.guest_albums[key].contains("duet"));
        }
        assert!(!index.joint_artist_names.contains("a & b"));
        assert_eq!(
            index.compilations.artist_label(&joint),
            joint.track_artist()
        );
        assert!(
            index.compilations.guest_albums[&performer_key("Belle & Sebastian")].contains("guest")
        );
    }
    #[test]
    fn tagged_and_various_artist_compilations_group_appearances_without_hiding_solo_artists() {
        let artists = [artist("A"), artist("B"), artist("Various Artists")];
        let albums = [
            album("solo", "A", false, 1),
            album("tagged", "A", true, 2),
            album("va", "Various Artists", false, 2),
        ];
        let tracks = [
            track("solo", "A"),
            track("tagged", "A"),
            track("tagged", "B"),
            track("va", "A"),
            track("va", "B"),
        ];
        let result = ArtistIndex::build(&artists, &albums, &tracks);
        assert_eq!(result.compilations.albums.len(), 2);
        assert_eq!(result.compilations.artist_map["B"], ["tagged", "va"]);
        assert_eq!(
            result.compilations.artist_keys,
            HashSet::from(["B".into(), "Various Artists".into()])
        );
        assert!(result.aliases.is_empty());
    }

    #[test]
    fn single_performer_excerpt_of_a_multi_artist_release_remains_a_compilation() {
        let artists = [artist("Kind"), artist("B"), artist("Various Artists")];
        let mut whole = album("whole", "Various Artists", true, 2);
        whole.title = "the Compilation CD".into();
        let mut excerpt = album("excerpt", "Various Artists", true, 1);
        excerpt.title = "The compilation cd".into();
        let result = ArtistIndex::build(
            &artists,
            &[whole, excerpt],
            &[
                track("whole", "Kind"),
                track("whole", "B"),
                track("excerpt", "Kind"),
            ],
        );
        assert_eq!(result.compilations.albums.len(), 2);
        assert!(result.compilations.artist_keys.contains("Kind"));
        assert!(!result.compilations.single_artist.contains_key("Kind"));
        assert_eq!(result.compilations.artist_map["Kind"], ["whole", "excerpt"]);
        assert_eq!(result.compilations.complete_releases["excerpt"], "whole");
    }
    #[test]
    fn unrelated_single_artist_collection_with_the_same_title_is_not_an_excerpt() {
        let artists = [artist("A"), artist("B"), artist("Various Artists")];
        let mut compilation = album("comp", "Various Artists", true, 2);
        compilation.title = "Greatest Hits".into();
        let mut solo = album("solo", "A", true, 1);
        solo.title = "Greatest Hits".into();
        let mut a = track("comp", "A");
        a.title = "First song".into();
        let mut b = track("comp", "B");
        b.title = "Second song".into();
        let mut c = track("solo", "A");
        c.title = "Different song".into();
        let result = ArtistIndex::build(&artists, &[compilation, solo], &[a, b, c]);
        assert_eq!(result.compilations.albums.len(), 1);
        assert!(result.compilations.complete_releases.is_empty());
        assert_eq!(result.compilations.single_artist["A"][0].rating_key, "solo");
        assert!(!result.compilations.artist_keys.contains("A"));
    }
    #[test]
    fn explicitly_named_compilation_joins_disjoint_artist_records() {
        let title = "VA - Mutiny on the Bowery (Mystic Sounds of USA Cities Vol. 6) 1986";
        let mut albums = vec![
            album("a", "A", false, 1),
            album("b", "B", false, 1),
            album("va", "Various Artists", true, 1),
        ];
        for album in &mut albums {
            album.title = title.into();
        }
        let tracks = [track("a", "A"), track("b", "B"), track("va", "C")];
        let result = ArtistIndex::build(&[artist("A"), artist("B"), artist("C")], &albums, &tracks);
        assert_eq!(result.compilations.release_members["va"], ["a", "b", "va"]);
        assert_eq!(result.compilations.complete_releases["a"], "va");
        assert_eq!(result.compilations.complete_releases["b"], "va");
        assert!(result.compilations.single_artist.is_empty());
        for album in &mut albums {
            album.title = "Split".into();
        }
        let independent = ArtistIndex::build(&[], &albums, &tracks);
        assert!(independent.compilations.release_members.is_empty());
        albums[0].title = title.into();
        albums[1].title = title.into();
        albums[0].year = Some(1986);
        albums[1].year = Some(2001);
        assert!(
            ArtistIndex::build(&[], &albums, &tracks)
                .compilations
                .release_members
                .is_empty()
        );
    }

    #[test]
    fn guest_credits_do_not_make_an_ordinary_album_a_compilation() {
        let result = ArtistIndex::build(
            &[artist("A"), artist("B")],
            &[album("duet", "A", false, 2)],
            &[track("duet", "A"), track("duet", "B")],
        );
        assert!(result.compilations.albums.is_empty());
        assert!(result.compilations.artist_keys.is_empty());
    }

    #[test]
    fn single_artist_collections_are_reassigned_only_with_complete_performer_data() {
        let artists = [artist("The A"), artist("Various Artists")];
        let albums = [album("hits", "The A", true, 2)];
        let tracks = [track("hits", "A"), track("hits", "The A")];
        let result = ArtistIndex::build(&artists, &albums, &tracks);
        assert_eq!(
            result.compilations.single_artist["The A"][0].rating_key,
            "hits"
        );
        assert!(result.compilations.albums.is_empty());
        assert!(!result.compilations.artist_keys.contains("The A"));
        assert_eq!(result.album_display["hits"], "A");

        for tracks in [
            vec![tracks[0].clone()],
            vec![tracks[0].clone(), track("hits", "")],
            vec![tracks[0].clone(), track("hits", "Unknown Artist")],
            vec![tracks[0].clone(), track("hits", "Various Artists")],
        ] {
            let result = ArtistIndex::build(&artists, &albums, &tracks);
            assert!(result.compilations.single_artist.is_empty());
            assert_eq!(result.compilations.albums.len(), 1);
            assert!(result.compilations.artist_keys.contains("The A"));
        }
    }

    #[test]
    fn tagged_singles_collection_with_guest_credits_stays_under_its_lead_artist() {
        let albums = [album("mgm", "Micky Dolenz", true, 2)];
        let artist = [artist("Micky Dolenz")];
        let tagged = track("mgm", "Micky Dolenz with Christian Nesmith & Circe Link");
        let solo = track("mgm", "Micky Dolenz");
        let result = ArtistIndex::build(&artist, &albums, &[tagged, solo.clone()]);
        assert!(result.compilations.albums.is_empty());
        assert_eq!(
            result.compilations.single_artist["Micky Dolenz"][0].rating_key,
            "mgm"
        );
        let result = ArtistIndex::build(&artist, &albums, &[solo, track("mgm", "Another Artist")]);
        assert_eq!(result.compilations.albums.len(), 1);
    }

    #[test]
    fn various_artist_credits_survive_single_performer_and_incomplete_track_lists() {
        let artists = [artist("2.3"), artist("Various Artists")];
        for credited_artist in ["Various Artists", "Various"] {
            for tagged in [false, true] {
                for count in [Some(1), Some(27), None] {
                    let mut release = album("mutant-pop", "Various Artists", tagged, 1);
                    release.title = "Mutant Pop: 78/79".into();
                    release.parent_title = Some(credited_artist.into());
                    release.leaf_count = count;
                    let result =
                        ArtistIndex::build(&artists, &[release], &[track("mutant-pop", "2.3")]);
                    assert_eq!(result.compilations.albums.len(), 1);
                    assert!(result.compilations.single_artist.is_empty());
                    assert!(result.compilations.artist_keys.contains("2.3"));
                    assert!(result.compilations.artist_keys.contains("Various Artists"));
                    assert_eq!(result.compilations.artist_map["2.3"], ["mutant-pop"]);
                    assert!(!result.album_display.contains_key("mutant-pop"));
                }
            }
        }
    }

    #[test]
    fn compilation_ownership_does_not_require_loaded_performer_metadata() {
        let artists = [artist("Various Artists")];
        let release = album("teenline", "Various Artists", false, 27);
        for tracks in [vec![], vec![track("teenline", "Unknown Artist")]] {
            let result = ArtistIndex::build(&artists, std::slice::from_ref(&release), &tracks);
            assert_eq!(result.compilations.albums.len(), 1);
            assert!(result.compilations.artist_keys.contains("Various Artists"));
            assert!(result.compilations.artist_map.is_empty());
            assert!(result.compilations.single_artist.is_empty());
        }
    }

    #[test]
    fn performer_names_never_borrow_another_artists_id() {
        let artists = [artist("Various Artists")];
        let mut tracks = [track("comp", "A"), track("comp", "B")];
        for t in &mut tracks {
            t.grandparent_rating_key = Some("Various Artists".into());
        }
        let result = ArtistIndex::build(
            &artists,
            &[album("comp", "Various Artists", true, 2)],
            &tracks,
        );
        assert_eq!(result.track_artists.len(), 2);
        assert!(
            result
                .compilations
                .artist_map
                .contains_key("track_artist:a")
        );
        assert!(
            result
                .compilations
                .artist_map
                .contains_key("track_artist:b")
        );
        assert!(
            !result
                .compilations
                .artist_map
                .contains_key("Various Artists")
        );
    }

    #[test]
    fn missing_or_placeholder_performers_do_not_panic_or_reassign() {
        for name in ["", "Unknown Artist", "Various Artists"] {
            let result = ArtistIndex::build(
                &[],
                &[album("x", "Various Artists", true, 1)],
                &[track("x", name)],
            );
            assert!(result.compilations.single_artist.is_empty());
        }
    }
}
