use super::*;
use iced::advanced::Overlay;
use iced::overlay::menu;
use iced::widget::scrollable;

struct Popup<'a, M> {
    field: Rectangle,
    scroll: &'a mut Tree,
    content: Element<'a, M>,
}

struct Rows<'a, T, M> {
    items: &'a [T],
    labels: &'a [Label],
    highlighted: &'a mut Option<usize>,
    open: &'a mut bool,
    choose: &'a dyn Fn(T) -> M,
    height: f32,
    inset: f32,
}

pub(super) fn open<'a, T: Clone, M: 'a>(
    state: &'a mut State,
    field: Rectangle,
    padding: Padding,
    line: f32,
    items: &'a [T],
    choose: &'a dyn Fn(T) -> M,
) -> overlay::Element<'a, M, Theme, Renderer> {
    let rows = Rows {
        items,
        labels: &state.labels[..items.len()],
        highlighted: &mut state.hovered,
        open: &mut state.open,
        choose,
        height: line + padding.y(),
        inset: padding.left,
    };
    let content: Element<'_, M> = scrollable(Element::new(rows)).height(Length::Shrink).into();
    state.scroll.diff(content.as_widget());
    overlay::Element::new(Box::new(Popup {
        field,
        scroll: &mut state.scroll,
        content,
    }))
}

impl<M> Overlay<M, Theme, Renderer> for Popup<'_, M> {
    fn layout(&mut self, r: &Renderer, window: Size) -> layout::Node {
        let below = window.height - self.field.y - self.field.height;
        let above = self.field.y;
        let available = Size::new((window.width - self.field.x).max(0.), above.max(below));
        let limits = layout::Limits::new(Size::ZERO, available).width(self.field.width);
        let node = self.content.as_widget_mut().layout(self.scroll, r, &limits);
        let y = if above >= below {
            above - node.size().height
        } else {
            above + self.field.height
        };
        node.move_to(Point::new(self.field.x, y))
    }
    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        r: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        self.content.as_widget_mut().update(
            self.scroll,
            event,
            layout,
            cursor,
            r,
            clipboard,
            shell,
            &layout.bounds(),
        );
    }
    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        r: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(self.scroll, layout, cursor, &layout.bounds(), r)
    }
    fn draw(
        &self,
        r: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let style = menu::default(theme);
        let bounds = layout.bounds();
        r.fill_quad(
            renderer::Quad {
                bounds,
                border: style.border,
                shadow: style.shadow,
                ..renderer::Quad::default()
            },
            style.background,
        );
        self.content
            .as_widget()
            .draw(self.scroll, r, theme, defaults, layout, cursor, &bounds);
    }
}

impl<T: Clone, M> Widget<M, Theme, Renderer> for Rows<'_, T, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let full = Size::new(0., self.items.len() as f32 * self.height);
        layout::Node::new(limits.resolve(Length::Fill, Length::Shrink, full))
    }
    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(*viewport) && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if !cursor.is_over(*viewport) {
            return;
        }
        let Some(p) = cursor.position_in(layout.bounds()) else {
            return;
        };
        let index = (p.y / self.height) as usize;
        let Some(item) = self.items.get(index) else {
            return;
        };
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) if *self.highlighted != Some(index) => {
                *self.highlighted = Some(index);
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                *self.open = false;
                shell.publish((self.choose)(item.clone()));
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }
    fn draw(
        &self,
        _: &Tree,
        r: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let area = layout.bounds();
        let Some(clip) = area.intersection(viewport) else {
            return;
        };
        let style = menu::default(theme);
        let start = ((clip.y - area.y) / self.height).floor() as usize;
        let end = ((clip.y + clip.height - area.y) / self.height).ceil() as usize;
        for index in start..end.min(self.labels.len()) {
            let row = Rectangle {
                y: area.y + self.height * index as f32,
                height: self.height,
                ..area
            };
            let color = if *self.highlighted == Some(index) {
                let edge = style.border.width;
                let bounds = Rectangle {
                    x: row.x + edge,
                    width: row.width - 2. * edge,
                    ..row
                };
                r.fill_quad(
                    renderer::Quad {
                        bounds,
                        border: iced::border::rounded(style.border.radius),
                        ..renderer::Quad::default()
                    },
                    style.selected_background,
                );
                style.selected_text_color
            } else {
                style.text_color
            };
            // Paragraphs carry their own clip through the scroll translation.
            let paragraph = &self.labels[index];
            let top = row.center_y() - paragraph.min_height() * 0.5;
            r.fill_paragraph(
                paragraph.raw(),
                Point::new(row.x + self.inset, top),
                color,
                clip,
            );
        }
    }
}

#[cfg(test)]
mod tests;
