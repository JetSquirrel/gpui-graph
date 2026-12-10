use gpui::{
    AnyElement, App, BorderStyle, Bounds, FontWeight, Hsla, IntoElement, ParentElement as _,
    PathBuilder, Pixels, Point, ShapedLine, SharedString, Styled as _, TextAlign, TextRun, Window,
    div, point, px, quad, size,
};

use std::{cmp::Ordering, collections::HashSet};

use super::visual::Vertex;
use super::{Item, NetworkGraph};
use crate::geometry::{
    TriangleBatch, circles_hull, draw_self_loop, segment_may_intersect, smooth_closed,
};
use crate::model::Node;
use crate::style::{GraphColors, GraphMetrics, LabelMode};

#[derive(Clone, Copy, PartialEq)]
enum EdgeState {
    Normal = 0,
    Dimmed = 1,
    Active = 2,
    Selected = 3,
}

impl NetworkGraph {
    fn vertex_color(&self, v: usize, cx: &App) -> Hsla {
        match self.vis.vertices[v] {
            Vertex::Node(i) => self.color_of(&self.nodes[i], cx),
            Vertex::Group(g) => self.group_color(g),
        }
    }

    pub(super) fn paint_graph(
        &self,
        bounds: Bounds<Pixels>,
        colors: &GraphColors,
        metrics: &GraphMetrics,
        show_focus: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let zoom = self.zoom;
        let selected = self.selected_item();
        let focus = self.hovered.or(selected);
        let vis = &self.vis;
        let dimming = self.focus_dimming;
        let in_focus = |v: usize| match focus {
            _ if !dimming => true,
            None => true,
            Some(Item::Vertex(f)) => v == f || vis.neighbors[f].binary_search(&v).is_ok(),
            Some(Item::Edge(e)) => v == vis.edges[e].source || v == vis.edges[e].target,
        };
        let visible = bounds.dilate(px(40.));

        if self.group_hulls {
            self.paint_hulls(focus.is_some(), metrics, window, cx);
        }

        // Edges are batched into one path per state to keep draw calls low;
        // merged edges get their own path because their width varies.
        let stroke = (1.2 * zoom.sqrt()).clamp(0.6, 2.);
        // Lines and arrowheads share a batch: same color, one path.
        let mut batches: Vec<TriangleBatch> = [1., 1., 1.6, 2.2]
            .iter()
            .map(|w| TriangleBatch::new(stroke * w))
            .collect();
        let mut bundles: Vec<(TriangleBatch, EdgeState)> = Vec::new();
        let mut edge_labels = Vec::new();

        for (ei, e) in vis.edges.iter().enumerate() {
            let geom = self.edge_geometry(ei);
            let (a, b) = (geom.eval(0.), geom.eval(1.));
            let rs = vis.bodies[e.source].radius * zoom;
            let rt = vis.bodies[e.target].radius * zoom;
            let on_screen = if e.source == e.target {
                // The loop reaches three radii out from its node.
                visible.dilate(px(rs.max(6.) * 3.)).contains(&a)
            } else {
                segment_may_intersect(visible, a, b)
            };
            if !on_screen {
                continue;
            }
            let state = if selected == Some(Item::Edge(ei)) {
                EdgeState::Selected
            } else {
                match focus {
                    None => EdgeState::Normal,
                    Some(Item::Vertex(f)) if e.source == f || e.target == f => EdgeState::Active,
                    Some(Item::Edge(x)) if x == ei => EdgeState::Active,
                    Some(_) if dimming => EdgeState::Dimmed,
                    Some(_) => EdgeState::Normal,
                }
            };
            let count = e.edges.len();
            let width_scale = if count > 1 {
                1. + (count as f32).ln() * 0.8
            } else {
                1.
            };
            let mut own = (count > 1).then(|| {
                let w = stroke
                    * width_scale
                    * if state == EdgeState::Normal || state == EdgeState::Dimmed {
                        1.
                    } else {
                        1.4
                    };
                TriangleBatch::new(w.min(10.))
            });
            let batch = match &mut own {
                Some(b) => b,
                None => &mut batches[state as usize],
            };

            if e.source == e.target {
                draw_self_loop(batch, a, rs);
            } else {
                let arrow = (6. + stroke * 2.) * width_scale.sqrt();
                let gap = if self.arrows { rt + arrow } else { rt };
                geom.stroke(batch, geom.t_from_start(rs), geom.t_from_end(gap));
                if self.arrows && zoom > 0.25 {
                    let tip = geom.point_from_end(rt);
                    let (dx, dy) = geom.end_direction();
                    let (nx, ny) = (-dy * arrow * 0.45, dx * arrow * 0.45);
                    let (bx, by) = (tip.x.as_f32() - dx * arrow, tip.y.as_f32() - dy * arrow);
                    batch.triangle(
                        tip,
                        point(px(bx + nx), px(by + ny)),
                        point(px(bx - nx), px(by - ny)),
                    );
                }
            }
            if let Some(b) = own {
                bundles.push((b, state));
            }

            let emphasized = matches!(state, EdgeState::Active | EdgeState::Selected);
            let text: SharedString = if count > 1 {
                format!("×{count}").into()
            } else {
                self.edges[e.edges[0]].data.label.clone()
            };
            let label_visible = self.edge_labels
                && !text.is_empty()
                && e.source != e.target
                && (emphasized
                    || (state == EdgeState::Normal && (zoom >= 1.1 || (count > 1 && zoom >= 0.4))));
            if label_visible {
                edge_labels.push((geom.midpoint(), text, emphasized));
            }
        }

        let edge_colors = [
            colors.edge,
            // Faded, not gone: the rest of the graph stays a click target.
            colors.edge.opacity(0.3),
            colors.edge_active,
            colors.selection,
        ];
        let paint = |batch: TriangleBatch, color: Hsla, window: &mut Window| {
            if let Some(path) = batch.build() {
                window.paint_path(path, color);
            }
        };
        // Dimmed first so emphasized edges land on top.
        for state in [
            EdgeState::Dimmed,
            EdgeState::Normal,
            EdgeState::Active,
            EdgeState::Selected,
        ] {
            let color = edge_colors[state as usize];
            for (b, _) in bundles.iter_mut().filter(|b| b.1 == state) {
                paint(std::mem::replace(b, TriangleBatch::new(0.)), color, window);
            }
            let b = std::mem::replace(&mut batches[state as usize], TriangleBatch::new(0.));
            paint(b, color, window);
        }

        // One record of drawn label areas for node and edge labels alike, so
        // relationship types do not stack on each other or on node names.
        let mut placed = LabelGrid::default();
        // Vertices, then labels above all of them.
        let mut labels = Vec::new();
        // Group sizes are text, which a layer draws above all its quads: they
        // are painted after it so a node on top still covers them.
        let mut group_counts = Vec::new();
        // One layer for every node: GPUI 0.3.14 splits each rounded quad
        // into five primitives, and inserting each one into the scene's
        // bounds tree cost more than the rest of the frame. Quads within a
        // layer keep their paint order, so overlapping nodes stack as before.
        window.paint_layer(|window| {
            for (v, b) in vis.bodies.iter().enumerate() {
                let c = self.to_screen(b.pos);
                let r = b.radius * zoom;
                // By its edge, not its center: a big node stays until it is all out.
                if !visible.dilate(px(r)).contains(&c) {
                    continue;
                }
                let base = self.vertex_color(v, cx);
                let faded = !in_focus(v);
                let is_selected = selected == Some(Item::Vertex(v));
                let is_hovered = self.hovered == Some(Item::Vertex(v));
                let is_group = matches!(vis.vertices[v], Vertex::Group(_));
                let rr = r + if is_hovered { 2. } else { 0. };
                // Node paint styles (Patch B); groups carry none.
                let style_node = match vis.vertices[v] {
                    Vertex::Node(i) => Some(&self.nodes[i]),
                    Vertex::Group(_) => None,
                };
                let hollow = style_node.is_some_and(|n| n.hollow);
                let dashed = style_node.is_some_and(|n| n.border_dashed);
                let bridge_ring = style_node.is_some_and(|n| n.ring);
                let tick = style_node.is_some_and(|n| n.tick);
                let centre_dot = style_node.is_some_and(|n| n.centre_dot);
                let corner_mark = style_node.is_some_and(|n| n.corner_mark);

                if is_selected || is_hovered {
                    let halo = rr + 6.;
                    window.paint_quad(
                        gpui::fill(circle(c, halo), base.opacity(0.25)).corner_radii(px(halo)),
                    );
                }
                if is_group {
                    // A second, outer ring marks a collapsed group.
                    let outer = rr + 3.;
                    let ring_color = if faded {
                        base.opacity(0.3)
                    } else {
                        base.opacity(0.6)
                    };
                    window.paint_quad(quad(
                        circle(c, outer),
                        px(outer),
                        gpui::transparent_black(),
                        px(1.5),
                        ring_color,
                        BorderStyle::Solid,
                    ));
                }
                let border_width = if is_selected {
                    (r * 0.18).clamp(2., 4.)
                } else {
                    (r * 0.12).clamp(1., 2.)
                };
                // Hollow and dashed borders carry the node colour at full
                // strength, so a translucent fill still outlines visibly.
                // Selection still wins the solid border outright.
                let carried = base.alpha(1.0).opacity(if faded { 0.4 } else { 1.0 });
                let border = if is_selected {
                    colors.selection
                } else if hollow && !dashed {
                    carried
                } else if dashed {
                    // Painted as dash segments below, over a borderless fill.
                    gpui::transparent_black()
                } else if faded {
                    colors.background.opacity(0.4)
                } else {
                    colors.background
                };
                let fill = match style_node {
                    Some(node) => fill_for(node, base),
                    None => base,
                };
                let fill = if faded { fill.opacity(0.4) } else { fill };
                window.paint_quad(quad(
                    circle(c, rr),
                    px(rr),
                    fill,
                    px(border_width),
                    border,
                    BorderStyle::Solid,
                ));
                if dashed && !is_selected {
                    // Circumferential dashes centred on the border band,
                    // inside the rim; the count comes from `dash_segments`
                    // and the lengths renormalize so the loop closes.
                    let band = (rr - border_width / 2.).max(1.);
                    let segments = dash_segments(band, zoom).max(1);
                    let pitch = std::f32::consts::TAU * band / segments as f32;
                    let mut path = PathBuilder::stroke(px(border_width))
                        .dash_array(&[px(pitch * 2. / 3.), px(pitch / 3.)]);
                    let steps = ((band / 4.).ceil() as usize).clamp(24, 96);
                    for k in 0..=steps {
                        let a = k as f32 / steps as f32 * std::f32::consts::TAU;
                        let pt = point(
                            px(c.x.as_f32() + band * a.cos()),
                            px(c.y.as_f32() + band * a.sin()),
                        );
                        if k == 0 {
                            path.move_to(pt);
                        } else {
                            path.line_to(pt);
                        }
                    }
                    path.close();
                    if let Ok(dashes) = path.build() {
                        window.paint_path(dashes, carried);
                    }
                }
                if bridge_ring {
                    // Second concentric border, in the foreground ink so it
                    // reads over any fill; selection keeps its own rings.
                    let outer = rr + 2.5 * zoom;
                    let ring_colour = colors.foreground.opacity(if faded { 0.35 } else { 0.85 });
                    window.paint_quad(quad(
                        circle(c, outer),
                        px(outer),
                        gpui::transparent_black(),
                        px(border_width),
                        ring_colour,
                        BorderStyle::Solid,
                    ));
                }
                if show_focus && is_selected {
                    // Keyboard focus gets its own ring outside the selection ring.
                    let f = rr + if is_group { 7. } else { 4. };
                    window.paint_quad(quad(
                        circle(c, f),
                        px(f),
                        gpui::transparent_black(),
                        px(2.),
                        colors.focus_ring,
                        BorderStyle::Solid,
                    ));
                }

                match vis.vertices[v] {
                    Vertex::Group(g) if rr > 8. => {
                        let text: SharedString = self.groups[g].members.len().to_string().into();
                        let font = px((rr * 0.6).clamp(9., 18.));
                        let on_fill = colors.on_fill(base).opacity(if faded { 0.6 } else { 1. });
                        let line = shape(&text, font, on_fill, window);
                        let origin = point(c.x - line.width / 2., c.y - font * 0.6);
                        group_counts.push((line, origin, font * 1.2));
                    }
                    Vertex::Node(_) if b.fixed.is_some() && rr > 6. && !centre_dot => {
                        // Small pin marker for nodes that will not move with the layout.
                        let pin = (rr * 0.22).clamp(2., 4.);
                        window.paint_quad(
                            gpui::fill(circle(c, pin), colors.background.opacity(0.9))
                                .corner_radii(px(pin)),
                        );
                    }
                    _ => {}
                }

                if centre_dot {
                    let dot = (1.5 * zoom).max(r * 0.22);
                    let dot_colour = colors.on_fill(base).opacity(if faded { 0.6 } else { 1. });
                    window.paint_quad(gpui::fill(circle(c, dot), dot_colour).corner_radii(px(dot)));
                }
                if (tick || corner_mark) && rr > 4. {
                    // Shape markers in the foreground ink: the glyph carries
                    // the meaning, whatever the fill underneath.
                    let marker_colour = colors.foreground.opacity(if faded { 0.5 } else { 1.0 });
                    if tick {
                        // Outward triangle at the top of the ring (-90 deg):
                        // on the bridge ring when there is one, else the rim.
                        let on_ring = if bridge_ring { rr + 2.5 * zoom } else { rr };
                        let half_w = (2.2 * zoom).max(rr * 0.20);
                        let height = (3.0 * zoom).max(rr * 0.30);
                        let cy = c.y.as_f32();
                        let mut tri = PathBuilder::fill();
                        tri.move_to(point(c.x, px(cy - on_ring - height * 0.5)));
                        tri.line_to(point(
                            px(c.x.as_f32() - half_w),
                            px(cy - on_ring + height * 0.5),
                        ));
                        tri.line_to(point(
                            px(c.x.as_f32() + half_w),
                            px(cy - on_ring + height * 0.5),
                        ));
                        tri.close();
                        if let Ok(mark) = tri.build() {
                            window.paint_path(mark, marker_colour);
                        }
                    }
                    if corner_mark {
                        // Bookmark triangle on the upper-right rim (-45 deg),
                        // apex pointing outward along the radius.
                        let radial = (
                            std::f32::consts::FRAC_PI_4.cos(),
                            -std::f32::consts::FRAC_PI_4.sin(),
                        );
                        let tangent = (-radial.1, radial.0);
                        let half_w = (2.0 * zoom).max(rr * 0.18);
                        let height = (3.0 * zoom).max(rr * 0.26);
                        let rim = (c.x.as_f32() + rr * radial.0, c.y.as_f32() + rr * radial.1);
                        let base_c = (
                            rim.0 - radial.0 * height * 0.4,
                            rim.1 - radial.1 * height * 0.4,
                        );
                        let mut tri = PathBuilder::fill();
                        tri.move_to(point(
                            px(rim.0 + radial.0 * height * 0.6),
                            px(rim.1 + radial.1 * height * 0.6),
                        ));
                        tri.line_to(point(
                            px(base_c.0 - tangent.0 * half_w),
                            px(base_c.1 - tangent.1 * half_w),
                        ));
                        tri.line_to(point(
                            px(base_c.0 + tangent.0 * half_w),
                            px(base_c.1 + tangent.1 * half_w),
                        ));
                        tri.close();
                        if let Ok(mark) = tri.build() {
                            window.paint_path(mark, marker_colour);
                        }
                    }
                }

                let show_label = match self.label_mode {
                    LabelMode::Never => false,
                    _ if is_group => true,
                    LabelMode::Always => true,
                    // At any zoom: the overlap check below keeps the labels that
                    // fit, biggest (best connected) nodes first, so a dense graph
                    // shows its hubs by name and zooming in names the rest.
                    LabelMode::Auto => !faded,
                    LabelMode::Focus => focus.is_some() && !faded,
                };
                let text = match vis.vertices[v] {
                    Vertex::Node(i) => self.nodes[i].label.clone(),
                    Vertex::Group(g) => self.groups[g].label.clone(),
                };
                if show_label && !text.is_empty() {
                    labels.push(LabelCandidate {
                        vertex: v,
                        center: c,
                        radius: rr,
                        text,
                        faded,
                        emphasized: is_selected || is_hovered || is_group,
                        // A faded group label must not crowd out the focused nodes' labels.
                        forced: is_selected || is_hovered || (is_group && !faded),
                    });
                }
            }
        });
        for (line, origin, line_height) in group_counts {
            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
        }

        // Labels follow the theme's type scale, growing slightly with zoom.
        let font_size = (metrics.label.size * zoom.sqrt())
            .max(metrics.caption.size)
            .min(metrics.label.size * 1.2);
        let line_height = font_size * (metrics.label.line_height / metrics.label.size);
        // Except in `LabelMode::Always`, labels that would overlap one already
        // drawn are left out, in `label_order`. Zooming in spreads nodes apart,
        // so more labels fit. Labels shown last frame win ties, so they do not
        // flicker while the layout is still moving.
        let avoid_overlap = self.label_mode != LabelMode::Always;
        let previous = self.shown_labels.take();
        labels.sort_by(|a, b| label_order(a, b, &previous));
        let mut shown = HashSet::with_capacity(labels.len());
        for label in labels {
            let text = truncate(&label.text, 24);
            // Most labels of a dense graph do not fit: test an estimate first
            // and shape only the ones that may.
            if avoid_overlap && !label.forced {
                let estimate = Bounds::new(
                    point(
                        label.center.x - estimated_width(&text, font_size) / 2.,
                        label.center.y + px(label.radius) + metrics.space_xs,
                    ),
                    size(estimated_width(&text, font_size), line_height),
                );
                if !placed.fits(estimate) {
                    continue;
                }
            }
            let color = if label.faded {
                colors.muted.opacity(0.6)
            } else if label.emphasized {
                colors.foreground
            } else {
                colors.muted
            };
            let line = shape(&text, font_size, color, window);
            let c = label.center;
            let origin = point(
                c.x - line.width / 2.,
                c.y + px(label.radius) + metrics.space_xs,
            );
            let chip = (label.emphasized && !label.faded).then(|| {
                let pad = metrics.space_xs;
                Bounds::new(
                    origin - point(pad, px(0.)),
                    size(line.width + pad * 2., line_height),
                )
            });
            // Reserve the chip's area too, so no label slides under its edge.
            let rect = chip.unwrap_or(Bounds::new(origin, size(line.width, line_height)));
            if !placed.insert(rect, label.forced || !avoid_overlap) {
                continue;
            }
            shown.insert(label.vertex);
            if let Some(chip) = chip {
                window.paint_quad(
                    gpui::fill(chip, colors.background.opacity(0.9))
                        .corner_radii(metrics.radius_sm),
                );
            }
            let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
        }
        self.shown_labels.replace(shown);

        // Relationship types last, in the room node names left: "CALLS" on
        // every edge around a hub must not crowd out the hub's name.
        let caption = &metrics.caption;
        for (pos, text, active) in edge_labels {
            let color = if active {
                colors.foreground
            } else {
                colors.muted
            };
            let line = shape(&text, caption.size, color, window);
            let (w, h, pad) = (line.width, caption.line_height, metrics.space_xs);
            let chip = Bounds::new(
                point(pos.x - w / 2. - pad, pos.y - h / 2.),
                size(w + pad * 2., h),
            );
            // The edge in focus keeps its type even over a node name.
            if !placed.insert(chip, active) {
                continue;
            }
            window.paint_quad(
                gpui::fill(chip, colors.background.opacity(0.85)).corner_radii(metrics.radius_sm),
            );
            let _ = line.paint(
                point(pos.x - w / 2., pos.y - h / 2.),
                h,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        if show_focus {
            // Focus-visible ring for the graph itself, inset so ancestors cannot clip it.
            let ring = Bounds::new(
                bounds.origin + point(px(1.), px(1.)),
                bounds.size - size(px(2.), px(2.)),
            );
            window.paint_quad(quad(
                ring,
                metrics.radius_sm,
                gpui::transparent_black(),
                px(2.),
                colors.focus_ring,
                BorderStyle::Solid,
            ));
        }
    }

    /// Rounded convex hulls behind each expanded group with two or more visible members.
    fn paint_hulls(&self, dimmed: bool, metrics: &GraphMetrics, window: &mut Window, cx: &mut App) {
        let zoom = self.zoom;
        let padding = (14. * zoom.sqrt()).clamp(6., 20.);
        for (members, &g) in self.vis.clusters.iter().zip(&self.vis.cluster_groups) {
            if members.len() < 2 {
                continue;
            }
            let circles: Vec<(Point<Pixels>, f32)> = members
                .iter()
                .map(|&v| {
                    (
                        self.to_screen(self.vis.bodies[v].pos),
                        self.vis.bodies[v].radius * zoom,
                    )
                })
                .collect();
            let hull = circles_hull(&circles, padding);
            if hull.len() < 3 {
                continue;
            }
            let color = self.group_color(g);
            let (fill_alpha, line_alpha) = if dimmed { (0.04, 0.15) } else { (0.08, 0.35) };
            let mut fill = PathBuilder::fill();
            smooth_closed(&mut fill, &hull);
            if let Ok(path) = fill.build() {
                window.paint_path(path, color.opacity(fill_alpha));
            }
            let mut outline = PathBuilder::stroke(px(1.));
            smooth_closed(&mut outline, &hull);
            if let Ok(path) = outline.build() {
                window.paint_path(path, color.opacity(line_alpha));
            }

            if self.label_mode != LabelMode::Never {
                let top =
                    hull.iter().copied().fold(
                        (0., f32::MAX),
                        |best, p| if p.1 < best.1 { p } else { best },
                    );
                let text = truncate(&self.groups[g].label, 32);
                let caption = &metrics.caption;
                let line = shape(
                    &text,
                    caption.size,
                    color.opacity(if dimmed { 0.4 } else { 0.9 }),
                    window,
                );
                let origin = point(
                    px(top.0) - line.width / 2.,
                    px(top.1) - caption.line_height - metrics.space_xs,
                );
                let _ = line.paint(
                    origin,
                    caption.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn tooltip_element(
        &self,
        colors: &GraphColors,
        metrics: &GraphMetrics,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !self.tooltips || self.drag.as_ref().is_some_and(|d| d.moved) {
            return None;
        }
        let item = self.hovered?;
        let pointer = self.pointer?;
        let content = match &self.tooltip {
            Some(builder) => builder(&self.item_selection(item), colors, window, cx)?,
            None => self
                .default_tooltip(item, colors, metrics, cx)
                .into_any_element(),
        };
        // Beside the pointer, on the side with more room, so the tooltip is
        // not clipped at the right and bottom edges.
        let bounds = self.bounds.get();
        let (x, y) = (pointer.x - bounds.left(), pointer.y - bounds.top());
        let (w, h) = (bounds.size.width, bounds.size.height);
        let offset = metrics.space_md;
        let tip = div().absolute();
        let tip = if x > w * 0.6 {
            tip.right(w - x + offset)
        } else {
            tip.left(x + offset)
        };
        let tip = if y > h * 0.7 {
            tip.bottom(h - y + offset)
        } else {
            tip.top(y + offset)
        };
        Some(tip.child(content).into_any_element())
    }

    fn default_tooltip(
        &self,
        item: Item,
        colors: &GraphColors,
        metrics: &GraphMetrics,
        cx: &App,
    ) -> impl IntoElement {
        let (swatch, kicker, title, detail): (Option<Hsla>, SharedString, SharedString, String) =
            match item {
                Item::Vertex(v) => match self.vis.vertices[v] {
                    Vertex::Node(i) => {
                        let node = &self.nodes[i];
                        let mut kicker = node.category.to_string();
                        if let Some(g) = self.node_group[i] {
                            kicker = format!("{kicker} · {}", self.groups[g].label);
                        }
                        (
                            Some(self.vertex_color(v, cx)),
                            kicker.into(),
                            node.label.clone(),
                            counted(self.degrees[i], "relationship"),
                        )
                    }
                    Vertex::Group(g) => (
                        Some(self.group_color(g)),
                        "Group".into(),
                        self.groups[g].label.clone(),
                        counted(self.groups[g].members.len(), "member"),
                    ),
                },
                Item::Edge(e) => {
                    let ve = &self.vis.edges[e];
                    let name = |v: usize| match self.vis.vertices[v] {
                        Vertex::Node(i) => self.nodes[i].label.clone(),
                        Vertex::Group(g) => self.groups[g].label.clone(),
                    };
                    let title: SharedString = if ve.edges.len() > 1 {
                        format!("{} relationships", ve.edges.len()).into()
                    } else {
                        self.edges[ve.edges[0]].data.label.clone()
                    };
                    (
                        None,
                        "Relationship".into(),
                        title,
                        format!("{} → {}", name(ve.source), name(ve.target)),
                    )
                }
            };
        div()
            .max_w_72()
            .px(metrics.space_sm)
            .py(metrics.space_xs)
            .rounded(metrics.radius_md)
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .shadow(metrics.shadow.clone())
            .text_size(metrics.caption.size)
            .line_height(metrics.caption.line_height)
            .text_color(colors.foreground)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .children(swatch.map(|c| div().size_2().rounded_full().bg(c)))
                    .child(div().text_color(colors.muted).child(kicker)),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(colors.muted).child(detail))
    }
}

/// Fill colour for a node: hollow nodes paint no fill at all (alpha 0,
/// the border carries the colour); solid nodes keep `base` untouched.
pub(crate) fn fill_for(node: &Node, base: Hsla) -> Hsla {
    if node.hollow { base.opacity(0.0) } else { base }
}

/// Number of dash segments around a border of screen radius `r` at
/// `zoom`: the dash length is `max(2*zoom, r*0.35)` with a gap of half
/// a dash, so radii above the zoom floor share a count (the dash grows
/// with the node) while the floor thins dashes out on small nodes.
pub(crate) fn dash_segments(r: f32, zoom: f32) -> usize {
    if !r.is_finite() || r <= 0. {
        return 1;
    }
    let zoom = if zoom.is_finite() && zoom > 0. {
        zoom
    } else {
        0.
    };
    let dash = (2. * zoom).max(r * 0.35);
    let pitch = dash * 1.5;
    ((std::f32::consts::TAU * r / pitch) as usize).max(1)
}

/// "1 member", "3 members".
fn counted(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn circle(c: Point<Pixels>, r: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(c.x - px(r), c.y - px(r)),
        size(px(r * 2.), px(r * 2.)),
    )
}

fn shape(text: &SharedString, font_size: Pixels, color: Hsla, window: &mut Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.clone(), font_size, &[run], None)
}

fn truncate(s: &SharedString, max: usize) -> SharedString {
    if s.chars().count() <= max {
        return s.clone();
    }
    let t: String = s.chars().take(max - 1).collect();
    format!("{t}…").into()
}

/// About how wide `text` sets at `font_size`, without shaping it: wide
/// (CJK) characters take a full em, others about half and a bit.
fn estimated_width(text: &str, font_size: Pixels) -> Pixels {
    let ems: f32 = text
        .chars()
        .map(|c| if c.len_utf8() >= 3 { 1. } else { 0.56 })
        .sum();
    font_size * ems
}

/// A node or group label waiting for a place on screen.
struct LabelCandidate {
    vertex: usize,
    center: Point<Pixels>,
    radius: f32,
    text: SharedString,
    faded: bool,
    /// Drawn on a chip in the foreground color.
    emphasized: bool,
    /// Drawn even if it overlaps another label.
    forced: bool,
}

/// Placement priority: forced labels, then labels of items in focus, then
/// labels shown last frame, then bigger nodes.
fn label_order(a: &LabelCandidate, b: &LabelCandidate, previous: &HashSet<usize>) -> Ordering {
    b.forced
        .cmp(&a.forced)
        .then(a.faded.cmp(&b.faded))
        .then(
            previous
                .contains(&b.vertex)
                .cmp(&previous.contains(&a.vertex)),
        )
        .then(b.radius.total_cmp(&a.radius))
}

/// Label rectangles already drawn this frame, bucketed by a coarse grid so a
/// new label is tested only against its neighbors.
#[derive(Default)]
struct LabelGrid {
    rects: Vec<Bounds<Pixels>>,
    cells: std::collections::HashMap<(i32, i32), Vec<usize>>,
}

impl LabelGrid {
    const CELL: f32 = 96.;
    /// Breathing room between neighboring labels.
    const GAP: f32 = 2.;

    fn cells(rect: Bounds<Pixels>) -> impl Iterator<Item = (i32, i32)> {
        let cell = |v: Pixels| (f32::from(v) / Self::CELL).floor() as i32;
        let (x0, x1) = (cell(rect.left()), cell(rect.right()));
        let (y0, y1) = (cell(rect.top()), cell(rect.bottom()));
        (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
    }

    /// Whether `rect` overlaps no recorded one.
    fn fits(&self, rect: Bounds<Pixels>) -> bool {
        let padded = Bounds::new(
            rect.origin - point(px(Self::GAP), px(Self::GAP)),
            rect.size + size(px(Self::GAP * 2.), px(Self::GAP * 2.)),
        );
        !Self::cells(padded).any(|key| {
            self.cells
                .get(&key)
                .is_some_and(|ids| ids.iter().any(|&i| self.rects[i].intersects(&padded)))
        })
    }

    /// Records `rect` unless it overlaps a recorded one; `force` records it
    /// regardless. Returns whether the label should be drawn.
    fn insert(&mut self, rect: Bounds<Pixels>, force: bool) -> bool {
        if !force && !self.fits(rect) {
            return false;
        }
        let id = self.rects.len();
        self.rects.push(rect);
        for key in Self::cells(rect) {
            self.cells.entry(key).or_default().push(id);
        }
        true
    }
}

#[cfg(test)]
mod label_grid_tests {
    use std::collections::HashSet;

    use super::{LabelCandidate, LabelGrid, estimated_width, label_order};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn wide_characters_are_estimated_wider() {
        let latin = estimated_width("abcd", px(10.));
        let cjk = estimated_width("资讯密度", px(10.));
        assert!(latin < cjk, "{latin:?} vs {cjk:?}");
        assert_eq!(cjk, px(40.));
    }

    #[test]
    fn fits_is_insert_without_recording() {
        let mut grid = LabelGrid::default();
        let rect = Bounds::new(point(px(0.), px(0.)), size(px(40.), px(10.)));
        assert!(grid.fits(rect));
        assert!(grid.fits(rect), "a test records nothing");
        assert!(grid.insert(rect, false));
        assert!(!grid.fits(rect));
    }

    fn candidate(vertex: usize, radius: f32, faded: bool, forced: bool) -> LabelCandidate {
        LabelCandidate {
            vertex,
            center: point(px(0.), px(0.)),
            radius,
            text: "".into(),
            faded,
            emphasized: forced,
            forced,
        }
    }

    #[test]
    fn focused_labels_beat_faded_bigger_ones() {
        let mut labels = [
            candidate(0, 30., true, false),  // big, faded
            candidate(1, 8., false, false),  // small neighbor in focus
            candidate(2, 10., false, true),  // hovered
            candidate(3, 12., false, false), // in focus, shown last frame
            candidate(4, 12., false, false), // in focus, same size, new
        ];
        let previous = HashSet::from([3]);
        labels.sort_by(|a, b| label_order(a, b, &previous));
        let order: Vec<usize> = labels.iter().map(|l| l.vertex).collect();
        assert_eq!(order, [2, 3, 4, 1, 0]);
    }

    fn rect(x: f32, y: f32) -> Bounds<gpui::Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(60.), px(14.)))
    }

    #[test]
    fn overlapping_labels_are_left_out_unless_forced() {
        let mut grid = LabelGrid::default();
        assert!(grid.insert(rect(0., 0.), false));
        assert!(!grid.insert(rect(30., 5.), false), "overlaps the first");
        assert!(grid.insert(rect(0., 40.), false), "clear of it");
        assert!(
            grid.insert(rect(30., 5.), true),
            "forced labels always draw"
        );
        // Across a grid cell boundary.
        assert!(grid.insert(rect(200., 90.), false));
        assert!(!grid.insert(rect(220., 100.), false));
    }
}

#[cfg(test)]
mod node_style_tests {
    use gpui::hsla;

    use super::{dash_segments, fill_for};
    use crate::model::Node;

    #[test]
    fn hollow_fill_is_transparent_and_solid_fill_keeps_alpha() {
        let n = Node::new("a", "A", "missing").hollow(true);
        assert_eq!(fill_for(&n, hsla(0.5, 0.5, 0.5, 1.0)).a, 0.0);

        let solid = Node::new("b", "B", "seed");
        let fill = fill_for(&solid, hsla(0.5, 0.5, 0.5, 0.8));
        assert_eq!(fill.a, 0.8);
        assert_eq!((fill.h, fill.s, fill.l), (0.5, 0.5, 0.5));
    }

    #[test]
    fn dash_count_follows_the_settled_dash_length() {
        // Dash length = max(2*zoom, r*0.35), gap = half a dash, so radii
        // above the zoom floor share a count, while the zoom floor
        // thins the dashes out on small nodes.
        assert_eq!(dash_segments(20.0, 1.0), 11);
        assert_eq!(dash_segments(8.0, 1.0), 11);
        assert_eq!(dash_segments(3.0, 1.0), 6);
        assert!(dash_segments(8.0, 1.0) > dash_segments(3.0, 1.0));
        assert_eq!(dash_segments(3.0, 2.0), 3);
        assert_eq!(dash_segments(0.0, 1.0), 1);
    }
}
