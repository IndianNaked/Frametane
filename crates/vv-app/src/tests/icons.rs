use super::*;

#[test]
fn every_icon_stays_inside_its_grid() {
    let inside = |(x, y): P, r: f32| (r..=GRID - r).contains(&x) && (r..=GRID - r).contains(&y);
    for icon in Icon::ALL {
        assert!(!icon.parts().is_empty());
        for part in icon.parts() {
            let ok = match *part {
                Line(p) | Loop(p) | Fill(p) => p.iter().all(|p| inside(*p, 0.0)),
                Ring(c, r) | Dot(c, r) | Arc(c, r, ..) => inside(c, r),
                Box(a, b, _) | FillBox(a, b, _) => {
                    inside(a, 0.0) && inside(b, 0.0) && a.0 < b.0 && a.1 < b.1
                }
            };
            assert!(ok, "{icon:?}");
        }
    }
}
