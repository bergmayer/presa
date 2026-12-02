//! Layout motion around stock controls; playback and navigation stay in the actor.
use super::*;
use gpui_kit::base::motion::{Transition, transition};
use std::time::Duration;

pub const SIDEBAR_WIDTH: f32 = crate::ui::layout::SIDEBAR_WIDTH;
pub const SIDEBAR_RAIL_WIDTH: f32 = 52.;
pub const SIDEBAR_DURATION: Duration = Duration::from_millis(320);
pub const COLUMN_DURATION: Duration = Duration::from_millis(180);
pub const PLAYER_DURATION: Duration = Duration::from_millis(360);
pub const TRANSPORT_HEIGHT: f32 = 72.;
pub const FOOTER_HEIGHT: f32 = 20.;
const GRID_RESIZE_SETTLE: Duration = Duration::from_millis(60);
const GRID_REFLOW: Duration = Duration::from_millis(220);

pub(super) struct GridLayout {
    pub width: Pixels,
    pub columns: usize,
    last_resize: std::time::Instant,
    reflow: Option<GridReflow>,
}

#[derive(Clone, Copy)]
pub(super) struct GridReflow {
    from: crate::app::view_options::AlbumGrid,
    to: crate::app::view_options::AlbumGrid,
    anchor: usize,
    started: std::time::Instant,
}

impl GridLayout {
    pub fn new(width: Pixels, columns: usize, now: std::time::Instant) -> Self {
        Self {
            width,
            columns,
            last_resize: now,
            reflow: None,
        }
    }

    pub fn observe(
        &mut self,
        width: Pixels,
        columns: usize,
        grid: crate::app::view_options::AlbumGrid,
        anchor: usize,
        animate: bool,
        now: std::time::Instant,
    ) -> (bool, bool) {
        let resized = width != self.width;
        if f32::from(width).round() != f32::from(self.width).round() {
            self.last_resize = now;
        }
        self.width = width;
        if columns == self.columns {
            return (resized, false);
        }
        if animate && now.duration_since(self.last_resize) < GRID_RESIZE_SETTLE {
            return (resized, true);
        }
        self.columns = columns;
        self.reflow = (animate && grid.columns > 1).then_some(GridReflow {
            from: grid,
            to: crate::app::view_options::AlbumGrid { columns, ..grid },
            anchor,
            started: now,
        });
        (true, false)
    }

    pub fn reflow(&self, now: std::time::Instant) -> Option<(GridReflow, f32)> {
        let reflow = self.reflow?;
        let t =
            now.saturating_duration_since(reflow.started).as_secs_f32() / GRID_REFLOW.as_secs_f32();
        (t < 1.).then(|| (reflow, (1. - t).powi(3)))
    }
}

impl GridReflow {
    pub fn tile_offset(
        self,
        position: usize,
        width: Pixels,
        height: Pixels,
        remaining: f32,
    ) -> (Point<Pixels>, f32) {
        let center = |grid: crate::app::view_options::AlbumGrid| {
            (position - grid.start(grid.band(position))) as f32 / grid.columns as f32
                + 0.5 / grid.columns as f32
        };
        let relative_band = |grid: crate::app::view_options::AlbumGrid| {
            grid.band(position) as f32 - grid.band(self.anchor) as f32
        };
        let rows = relative_band(self.from) - relative_band(self.to);
        (
            point(
                width * (center(self.from) - center(self.to)) * remaining,
                height * rows.clamp(-2., 2.) * remaining,
            ),
            if rows.abs() > 2. { 1. - remaining } else { 1. },
        )
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn album_grid_reflows_once_after_width_settles() {
    use crate::app::view_options::AlbumGrid;
    let start = std::time::Instant::now();
    let mut layout = GridLayout::new(px(560.), 4, start);
    let grid = AlbumGrid {
        first: 0,
        columns: 4,
    };
    let drag = start + Duration::from_millis(40);
    assert_eq!(
        layout.observe(px(710.), 5, grid, 16, true, drag),
        (true, true)
    );
    let stop = drag + Duration::from_millis(20);
    assert_eq!(
        layout.observe(px(836.), 6, grid, 16, true, stop),
        (true, true)
    );
    assert_eq!(layout.columns, 4);
    let ready = stop + GRID_RESIZE_SETTLE;
    assert_eq!(
        layout.observe(px(836.), 6, grid, 16, true, ready),
        (true, false)
    );
    assert_eq!(layout.columns, 6);
    let (reflow, remaining) = layout.reflow(ready).unwrap();
    assert_eq!(
        reflow.tile_offset(16, px(836.), px(120.), remaining).0.y,
        px(0.)
    );
    let (offset, opacity) = reflow.tile_offset(19, px(836.), px(120.), remaining);
    assert!(offset.x > px(0.));
    assert_eq!(offset.y, px(-120.));
    assert_eq!(opacity, 1.);
    let (_, halfway) = layout.reflow(ready + GRID_REFLOW / 2).unwrap();
    assert!(halfway > 0. && halfway < remaining);
    assert!(layout.reflow(ready + GRID_REFLOW).is_none());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneKey {
    Column(usize),
    Inspector,
}
pub struct PaneMotion {
    target: Bounds<Pixels>,
    seeded: bool,
}

impl Desktop {
    pub(super) fn presentation_duration(&self, duration: Duration) -> Duration {
        if self.drawn_presentation == self.snapshot.presentation.identity() {
            duration
        } else {
            Duration::ZERO
        }
    }

    pub(super) fn sample_column_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let animate = self
            .column_motion_until
            .is_some_and(|until| std::time::Instant::now() < until);
        let policy = Transition::new(if animate {
            COLUMN_DURATION
        } else {
            Duration::ZERO
        });
        for (key, pane) in &mut self.pane_targets {
            let live = match key {
                PaneKey::Column(index) => self
                    .snapshot
                    .columns
                    .get(*index)
                    .is_some_and(|column| !column.hidden && !column.metadata),
                PaneKey::Inspector => self.snapshot.has_inspector(),
            };
            let id = SharedString::from(format!(
                "column-motion-{}-{key:?}",
                self.snapshot.generation
            ));
            let collapsed = Bounds::new(
                point(pane.target.right(), pane.target.top()),
                size(px(0.), pane.target.size.height),
            );
            if !pane.seeded && live {
                transition(
                    id.clone(),
                    collapsed,
                    Transition::new(Duration::ZERO),
                    window,
                    cx,
                );
                pane.seeded = true;
            }
            let target = if live {
                pane.target
            } else {
                pane.seeded = false;
                collapsed
            };
            self.pane_presented
                .insert(*key, transition(id, target, policy.clone(), window, cx));
        }
    }
}

/// Reflow content at interpolated bounds; text and hit targets follow the pane
/// instead of scaling a screenshot. Kit retains ownership of the resize handles.
pub fn pane(
    key: PaneKey,
    child: AnyElement,
    owner: WeakEntity<Desktop>,
    presented: Option<Bounds<Pixels>>,
    animate: bool,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("pane-{key:?}")))
        .size_full()
        .child(
            canvas(
                move |bounds, window, cx| {
                    let changed = owner
                        .update(cx, |desktop, _| {
                            if desktop
                                .pane_targets
                                .get(&key)
                                .is_some_and(|pane| pane.target == bounds)
                            {
                                false
                            } else {
                                desktop
                                    .pane_targets
                                    .entry(key)
                                    .and_modify(|pane| pane.target = bounds)
                                    .or_insert(PaneMotion {
                                        target: bounds,
                                        seeded: false,
                                    });
                                true
                            }
                        })
                        .unwrap_or(false);
                    if changed {
                        let owner = owner.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = owner.update(cx, |_, cx| cx.notify());
                        });
                    }
                    let shown = if !animate || cx.reduce_motion() {
                        bounds
                    } else {
                        presented.unwrap_or_else(|| {
                            Bounds::new(
                                point(bounds.right(), bounds.top()),
                                size(px(0.), bounds.size.height),
                            )
                        })
                    };
                    let mut child = child;
                    child.layout_as_root(
                        size(
                            AvailableSpace::Definite(shown.size.width.max(px(1.))),
                            AvailableSpace::Definite(shown.size.height),
                        ),
                        window,
                        cx,
                    );
                    child.prepaint_at(shown.origin, window, cx);
                    child
                },
                |_, mut child, window, cx| child.paint(window, cx),
            )
            .size_full(),
        )
        .into_any_element()
}
