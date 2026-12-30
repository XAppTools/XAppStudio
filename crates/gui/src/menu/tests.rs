use super::*;
use iced::advanced::{clipboard, renderer::Headless};
use iced::{Color, Font};

#[test]
fn menu_text_stays_inside_the_visible_rows() {
    for top in [0, 32] {
        let mut r = Renderer::new(Font::DEFAULT, Pixels(16.));
        let labels = [Label::new(Text {
            font: Renderer::ICON_FONT,
            ..label(
                &r,
                Pixels(40.),
                f32::INFINITY,
                Renderer::CHECKMARK_ICON.to_string(),
            )
        })];
        let rows = Rows {
            items: &[()],
            labels: &labels,
            highlighted: &mut None,
            open: &mut true,
            choose: &|_| (),
            height: 64.,
            inset: 8.,
        };
        let node = layout::Node::new(Size::new(64., 64.));
        let clip = Rectangle::new(Point::new(0., top as f32), Size::new(64., 32.));
        rows.draw(
            &Tree::empty(),
            &mut r,
            &Theme::Light,
            &renderer::Style::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &clip,
        );
        let pixels = r.screenshot(Size::new(64, 64), 1., Color::TRANSPARENT);
        let mut visible = false;
        for (y, line) in pixels.as_chunks::<256>().0.iter().enumerate() {
            if line.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
                assert!((top..top + 32).contains(&y), "paint outside menu at y={y}");
                visible = true;
            }
        }
        assert!(visible);
    }
}

fn render(mut field: Element<'_, usize>) -> (Size, Vec<u8>, Vec<u8>) {
    let mut r = Renderer::new(Font::DEFAULT, Pixels(16.));
    let mut tree = Tree::new(field.as_widget());
    let widget = field.as_widget_mut();
    let size = Size::new(260., 180.);
    let viewport = Rectangle::new(Point::ORIGIN, size);
    let node = widget.layout(&mut tree, &r, &layout::Limits::new(Size::ZERO, size));
    let layout = Layout::new(&node);
    let style = renderer::Style::default();
    widget.draw(
        &tree,
        &mut r,
        &Theme::Light,
        &style,
        layout,
        mouse::Cursor::Unavailable,
        &viewport,
    );
    let closed = r.screenshot(Size::new(260, 180), 1., Color::TRANSPARENT);
    let click = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let mut messages = vec![];
    let mut shell = Shell::new(&mut messages);
    widget.update(
        &mut tree,
        &click,
        layout,
        mouse::Cursor::Available(layout.bounds().center()),
        &r,
        &mut clipboard::Null,
        &mut shell,
        &viewport,
    );
    let mut popup = widget
        .overlay(&mut tree, layout, &r, &viewport, Vector::ZERO)
        .unwrap();
    let menu = popup.as_overlay_mut();
    let bounds = menu.layout(&r, size);
    let cursor = mouse::Cursor::Available(bounds.bounds().center());
    menu.draw(&mut r, &Theme::Light, &style, Layout::new(&bounds), cursor);
    let opened = r.screenshot(Size::new(260, 180), 1., Color::TRANSPARENT);
    let mut shell = Shell::new(&mut messages);
    menu.update(
        &Event::Mouse(mouse::Event::CursorMoved {
            position: bounds.bounds().center(),
        }),
        Layout::new(&bounds),
        cursor,
        &r,
        &mut clipboard::Null,
        &mut shell,
    );
    menu.update(
        &click,
        Layout::new(&bounds),
        cursor,
        &r,
        &mut clipboard::Null,
        &mut shell,
    );
    drop(popup);
    assert_eq!(messages, [22]);
    assert!(
        widget
            .overlay(&mut tree, layout, &r, &viewport, Vector::ZERO)
            .is_none()
    );
    (node.size(), closed, opened)
}

#[test]
fn selection_matches_iced_and_selects_the_clicked_row() {
    let items = [11, 22, 33];
    for selected in [None, Some(11)] {
        let expected = render(
            iced::widget::pick_list(&items[..], selected, |x| x)
                .width(240)
                .text_size(14)
                .padding([9, 12])
                .placeholder("Select")
                .into(),
        );
        let actual = render(
            selection(&items, selected, |x| x)
                .width(240)
                .text_size(14)
                .padding([9, 12])
                .placeholder("Select")
                .into(),
        );
        assert_eq!(actual.0, expected.0);
        assert!(actual.1 == expected.1, "field pixels differ");
        assert!(actual.2 == expected.2, "menu pixels differ");
    }
}
