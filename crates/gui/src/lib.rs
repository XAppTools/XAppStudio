//! Selection controls shared by XAppStudio views.
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Text, Widget, layout, mouse, overlay, renderer,
    text::{self, Renderer as _},
    widget::{Tree, tree},
};
use iced::widget::{button, pick_list};
use iced::{
    Element, Event, Length, Padding, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector,
    alignment, keyboard, touch,
};

mod menu;

type Label = text::paragraph::Plain<<Renderer as text::Renderer>::Paragraph>;

struct State {
    open: bool,
    inside: bool,
    hovered: Option<usize>,
    modifiers: keyboard::Modifiers,
    labels: Vec<Label>,
    scroll: Tree,
}

/// A selector whose menu uses clipped paragraphs even for partially visible rows.
pub struct Selection<'a, T, M> {
    items: &'a [T],
    selected: Option<T>,
    choose: Box<dyn Fn(T) -> M + 'a>,
    hint: Option<String>,
    width: Length,
    padding: Padding,
    size: Option<Pixels>,
    style: fn(&Theme, pick_list::Status) -> pick_list::Style,
}

/// Build a selection field using the application's Iced theme.
pub fn selection<'a, T, M>(
    items: &'a [T],
    selected: Option<T>,
    choose: impl Fn(T) -> M + 'a,
) -> Selection<'a, T, M> {
    Selection {
        items,
        selected,
        choose: Box::new(choose),
        hint: None,
        width: Length::Shrink,
        padding: button::DEFAULT_PADDING,
        size: None,
        style: pick_list::default,
    }
}

impl<T, M> Selection<'_, T, M> {
    /// Set the label to show without a selection.
    pub fn placeholder(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    /// Set the field width.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
    /// Set the spacing around the field and menu labels.
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }
    /// Set the label size.
    pub fn text_size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }
    /// Set the field's theme function.
    pub fn style(mut self, style: fn(&Theme, pick_list::Status) -> pick_list::Style) -> Self {
        self.style = style;
        self
    }
}

impl<'a, T: Clone + ToString + PartialEq + 'a, M: 'a> From<Selection<'a, T, M>> for Element<'a, M> {
    fn from(field: Selection<'a, T, M>) -> Self {
        Element::new(field)
    }
}

fn line_height(size: Pixels) -> f32 {
    text::LineHeight::default().to_absolute(size).0
}

fn label<T>(renderer: &Renderer, size: Pixels, width: f32, content: T) -> Text<T> {
    Text {
        content,
        size,
        font: renderer.default_font(),
        bounds: Size::new(width, line_height(size)),
        align_x: text::Alignment::Default,
        align_y: alignment::Vertical::Top,
        line_height: text::LineHeight::default(),
        shaping: text::Shaping::default(),
        wrapping: text::Wrapping::default(),
    }
}

impl<T: Clone + ToString + PartialEq, M> Widget<M, Theme, Renderer> for Selection<'_, T, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State {
            open: false,
            inside: false,
            hovered: None,
            modifiers: keyboard::Modifiers::default(),
            labels: Vec::new(),
            scroll: Tree::empty(),
        })
    }
    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let size = self.size.unwrap_or_else(|| renderer.default_size());
        let template = label(renderer, size, f32::INFINITY, "");
        let count = self.items.len() + usize::from(self.hint.is_some());
        state.labels.resize_with(count, Label::default);
        let strings = self
            .items
            .iter()
            .map(ToString::to_string)
            .chain(self.hint.iter().cloned());
        let mut widest = 0.0_f32;
        for (paragraph, value) in state.labels.iter_mut().zip(strings) {
            let _ = paragraph.update(Text {
                content: &value,
                ..template
            });
            widest = widest.max(paragraph.min_width());
        }
        let natural = Size::new(widest + size.0 + self.padding.left, line_height(size));
        layout::Node::new(
            limits
                .width(self.width)
                .shrink(self.padding)
                .resolve(self.width, Length::Shrink, natural)
                .expand(self.padding),
        )
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let s = tree.state.downcast_mut::<State>();
        let inside = cursor.is_over(layout.bounds());
        if inside != s.inside {
            s.inside = inside;
            shell.request_redraw();
        }
        let index = || {
            self.items
                .iter()
                .position(|v| Some(v) == self.selected.as_ref())
        };
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys)) => s.modifiers = *keys,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if inside || s.open =>
            {
                s.open = !s.open;
                s.hovered = index();
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { y, .. },
            }) if inside && s.modifiers.command() && !s.open => {
                let next = if *y < 0. {
                    if self.selected.is_none() {
                        Some(0)
                    } else {
                        index().map(|n| n + 1)
                    }
                } else if *y > 0. {
                    if self.selected.is_none() {
                        self.items.len().checked_sub(1)
                    } else {
                        index().and_then(|n| n.checked_sub(1))
                    }
                } else {
                    None
                };
                if let Some(item) = next.and_then(|n| self.items.get(n)) {
                    shell.publish((self.choose)(item.clone()));
                }
                shell.capture_event();
            }
            _ => {}
        }
    }
    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        r: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let is_hovered = cursor.is_over(b);
        let status = if tree.state.downcast_ref::<State>().open {
            pick_list::Status::Opened { is_hovered }
        } else if is_hovered {
            pick_list::Status::Hovered
        } else {
            pick_list::Status::Active
        };
        let style = (self.style)(theme, status);
        r.fill_quad(
            renderer::Quad {
                bounds: b,
                border: style.border,
                ..renderer::Quad::default()
            },
            style.background,
        );
        let arrow = Text {
            font: Renderer::ICON_FONT,
            align_x: text::Alignment::Right,
            align_y: alignment::Vertical::Center,
            shaping: text::Shaping::Basic,
            ..label(
                r,
                r.default_size(),
                b.width,
                Renderer::ARROW_DOWN_ICON.to_string(),
            )
        };
        r.fill_text(
            arrow,
            Point::new(b.x + b.width - self.padding.right, b.center_y()),
            style.handle_color,
            *viewport,
        );
        let (content, color) = match &self.selected {
            Some(item) => (item.to_string(), style.text_color),
            None => match &self.hint {
                Some(hint) => (hint.clone(), style.placeholder_color),
                None => return,
            },
        };
        let size = self.size.unwrap_or_else(|| r.default_size());
        r.fill_text(
            Text {
                align_y: alignment::Vertical::Center,
                ..label(r, size, b.width - self.padding.x(), content)
            },
            Point::new(b.x + self.padding.left, b.center_y()),
            color,
            *viewport,
        );
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'_>,
        r: &Renderer,
        _: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        if !state.open {
            return None;
        }
        let size = self.size.unwrap_or_else(|| r.default_size());
        Some(menu::open(
            state,
            layout.bounds() + translation,
            self.padding,
            line_height(size),
            self.items,
            &self.choose,
        ))
    }
}
