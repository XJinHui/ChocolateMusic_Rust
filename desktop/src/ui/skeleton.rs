//! 占位区与结果共用分区、表头、封面和行高，移除时自动停止动画。
use super::*;
use gpui_kit::component::skeleton::Skeleton;

fn bar(width: f32, height: f32) -> Skeleton {
    Skeleton::new()
        .rounded(px(6.))
        .w(px(width))
        .h(px(height))
        .bg(blend(115., palette().skeleton[0], palette().skeleton[1]))
}

fn media_strip(id: &'static str) -> AnyElement {
    row()
        .id(id)
        .h(px(200.))
        .gap(px(10.))
        .items_start()
        .overflow_hidden()
        .flex_shrink_0()
        .children((0usize..12).map(|i| {
            column()
                .id(("media-placeholder", i))
                .gap_3()
                .items_center()
                .flex_shrink_0()
                .child(bar(TILE, TILE).rounded(px(TILE / 5.)))
                .child(bar(if i % 2 == 0 { 104. } else { 126. }, 16.))
        }))
        .into_any_element()
}

#[derive(Clone, Copy)]
pub enum Layout {
    Search,
    Playlist,
    Tracks,
}

pub fn loading(layout: Layout) -> Div {
    let shimmer = row()
        .absolute()
        .top_0()
        .bottom_0()
        .w(relative(0.42))
        .children([(0., 0.58), (0.58, 0.)].map(|(from, to)| {
            div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(palette().background).opacity(from), 0.),
                linear_color_stop(rgb(palette().background).opacity(to), 1.),
            ))
        }))
        .with_animation(
            "scan",
            Animation::new(Duration::from_millis(1550))
                .repeat()
                .with_max_fps(30.),
            |el, delta| el.left(relative(-0.44 + delta * 1.55)),
        );
    let mut page = column()
        .id("catalog-loading")
        .test_support()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden();
    page = match layout {
        Layout::Search => page
            .pt(px(10.))
            .gap(px(10.))
            .child(section_title("专辑", Glyph::Disc3, false))
            .child(media_strip("albums"))
            .child(section_title("歌手", Glyph::UserRound, false))
            .child(media_strip("singers"))
            .child(section_title("歌曲", Glyph::Music, false)),
        Layout::Playlist => page
            .child(
                row()
                    .h(px(170.))
                    .gap(px(30.))
                    .flex_shrink_0()
                    .child(bar(170., 170.).rounded(px(34.)))
                    .child(
                        column()
                            .gap_3()
                            .flex_1()
                            .h_full()
                            .pt_1()
                            .child(bar(180., 29.))
                            .child(bar(56., 17.))
                            .child(div().flex_1())
                            .child(bar(96., 45.).rounded_full()),
                    )
                    .child(
                        column()
                            .h_full()
                            .justify_end()
                            .pb(px(5.))
                            .child(bar(200., 30.).rounded_full()),
                    ),
            )
            .child(tags()),
        Layout::Tracks => page.child(tags()),
    };
    let body = page
        .children((0..16).map(|i| {
            let title = [132., 86., 152., 108., 175.][i % 5];
            div().h(px(ROW)).flex_shrink_0().child(
                row()
                    .id(("song-placeholder", i))
                    .px(px(15.))
                    .h(px(80.))
                    .child(div().w(px(35.)).child(bar(16., 14.)))
                    .child(bar(60., 60.).rounded(px(12.)))
                    .child(
                        column()
                            .flex_1()
                            .gap_2()
                            .mx(px(10.))
                            .min_w_0()
                            .overflow_hidden()
                            .child(bar(title, 18.))
                            .child(bar(title * 0.53, 14.)),
                    )
                    .child(div().w(px(70.)).child(bar(20., 20.).rounded_full()))
                    .child(div().w(px(200.)).mr(px(15.)).child(bar(90., 14.)))
                    .child(div().w(px(50.)).child(bar(40., 14.))),
            )
        }))
        .child(shimmer);
    column().flex_1().min_h_0().child(body)
}
