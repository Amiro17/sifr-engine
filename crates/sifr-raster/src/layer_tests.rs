//! Layers: what one costs, and which lists of them are refused. That a
//! layer's picture is right is held in `tests/canvas.rs`, against a
//! renderer that gives every layer the whole frame.

use sifr_core::display::{Paint as Colour, Path as Outline, Transform as Affine};

use super::*;

fn fill(path: Outline, rgba: [f32; 4]) -> DisplayItem {
    DisplayItem::Fill {
        node: "n".into(),
        path,
        paint: Colour { rgba },
        rule: Default::default(),
    }
}

fn push(opacity: f64, transform: [f64; 6]) -> DisplayItem {
    DisplayItem::PushLayer {
        node: "n".into(),
        opacity,
        transform: Affine(transform),
    }
}

const PLAIN: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[test]
fn unbalanced_layers_are_still_errors() {
    let list = |items| DisplayList {
        width: 10,
        height: 10,
        items,
    };
    let dot = || fill(Outline::circle([5.0, 5.0], 2.0), [1.0; 4]);
    for items in [
        vec![DisplayItem::PopLayer],
        vec![push(0.5, PLAIN), dot()],
        // Inside a layer that draws nothing, layers still have to balance.
        vec![push(0.5, PLAIN), push(0.5, PLAIN), DisplayItem::PopLayer],
        vec![push(0.0, PLAIN), dot()],
        // And inside one that is passed over.
        vec![
            push(0.0, PLAIN),
            push(0.5, PLAIN),
            dot(),
            DisplayItem::PopLayer,
        ],
    ] {
        assert!(render(&list(items), Backdrop::Transparent).is_err());
    }
    // A layer that shows nothing is passed over, with the layers in it.
    for unseen in [
        vec![push(0.0, PLAIN), dot(), DisplayItem::PopLayer],
        vec![
            push(0.0, PLAIN),
            push(0.5, PLAIN),
            dot(),
            DisplayItem::PopLayer,
            DisplayItem::PopLayer,
        ],
        vec![push(f64::NAN, PLAIN), dot(), DisplayItem::PopLayer],
    ] {
        let drawn = render(&list(unseen), Backdrop::Transparent).unwrap();
        assert!(drawn.data().iter().all(|&v| v == 0));
    }
}

#[test]
fn a_faint_dot_costs_a_layer_the_size_of_the_dot() {
    // 627 faint dots made a 1080p frame take 9 s when each had a layer the
    // size of the frame, blended whole.
    let dots: Vec<DisplayItem> = (0..627)
        .flat_map(|i| {
            let c = [
                10.0 + f64::from(i % 33) * 57.0,
                10.0 + f64::from(i / 33) * 55.0,
            ];
            [
                push(0.1, PLAIN),
                fill(Outline::circle(c, 1.4), [1.0; 4]),
                DisplayItem::PopLayer,
            ]
        })
        .collect();
    // Each is found where it is drawn, within a few pixels.
    for item in &dots {
        if let DisplayItem::Fill { path, .. } = item {
            let a = area(&path.0, &SAME, 0.0, 1920, 1080).expect("inside the frame");
            assert!(a.x1 - a.x0 <= 8 && a.y1 - a.y0 <= 8, "{a:?}");
        }
    }
    let list = DisplayList {
        width: 1920,
        height: 1080,
        items: dots,
    };
    let mut canvas = Canvas::new(1920, 1080, Backdrop::Transparent).unwrap();
    for pictures in 1..=2 {
        canvas.draw(&list, &Images::new()).unwrap();
        // Only that much of each layer is blended onto the picture,
        assert!(
            canvas.blended <= pictures * 627 * 64,
            "{} pixels blended",
            canvas.blended
        );
        // and one pixmap serves them all, wiped where it was drawn on.
        assert_eq!(canvas.spare.len(), 1);
        assert!(canvas.spare[0].data().iter().all(|&v| v == 0));
    }
    assert!(canvas.pixmap().data().iter().any(|&v| v > 0));
}
