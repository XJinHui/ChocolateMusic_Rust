use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::LazyLock;

pub const ROW: f32 = 90.;
pub const TILE: f32 = 150.;

/// 只在还有内容可滚动的一端显示原版的 24px 渐隐。
pub fn edge_fade(scroll: &ScrollHandle, top: bool) -> Div {
    let offset = -scroll.offset().y;
    let color = rgb(palette().background);
    let edge = |angle: f32| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(px(24.))
            .bg(linear_gradient(
                angle,
                linear_color_stop(color, 0.),
                linear_color_stop(color.opacity(0.), 1.),
            ))
    };
    div()
        .absolute()
        .inset_0()
        .when(top && offset > px(0.), |s| s.child(edge(180.).top_0()))
        .when(offset < scroll.max_offset().y, |s| {
            s.child(edge(0.).bottom_0())
        })
}

pub fn blend(angle: f32, from: u32, to: u32) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(rgb(from), 0.),
        linear_color_stop(rgb(to), 1.),
    )
}

pub fn accent() -> Background {
    blend(120., palette().accent[0], palette().accent[1])
}
pub fn selected() -> Background {
    blend(105., palette().selected[0], palette().selected[1])
}

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn column() -> Div {
    div().flex().flex_col()
}
pub fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(palette().secondary))
        .truncate()
        .child(text.into())
}
pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(24.))
        .font_weight(FontWeight::BOLD)
        .truncate()
        .child(text.into())
}

pub fn tap(
    cx: &Context<MusicView>,
    f: impl Fn(&mut MusicView, &mut Context<MusicView>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        f(this, cx);
    })
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
) -> base::ObservedElement<Stateful<Div>> {
    row()
        .id(id)
        .test_support()
        .justify_center()
        .px_4()
        .h(px(34.))
        .rounded(px(12.))
        .gap_2()
        .flex_shrink_0()
        .bg(rgb(palette().panel))
        .when(primary, |s| s.bg(accent()))
        .text_color(rgb(if primary {
            palette().white
        } else {
            palette().music_name
        }))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |b| {
            b.bg(rgb(if primary {
                palette().accent[0]
            } else {
                palette().floating
            }))
        })
        .child(label.into())
}

pub fn empty(title: impl Into<SharedString>, sub: impl Into<SharedString>) -> Div {
    column()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .px_5()
        .child(
            div()
                .text_color(rgb(palette().secondary))
                .child(bi!("disc", 44.)),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(18.))
                .child(title.into()),
        )
        .child(muted(sub).max_w_full())
}

pub fn data_image(url: &str) -> Option<Arc<Image>> {
    let (_, payload) = url.split_once(',')?;
    let bytes = STANDARD.decode(payload).ok()?;
    from_bytes(bytes)
}

fn from_bytes(bytes: Vec<u8>) -> Option<Arc<Image>> {
    let format = ImageFormat::from_mime_type(infer::get(&bytes)?.mime_type())?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

struct Artwork;
impl Asset for Artwork {
    type Source = String;
    type Output = Option<Arc<Image>>;
    fn load(url: String, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(reqwest::Client::new);
        let task = tokio::spawn(async move {
            let url =
                if let Some(json) = url.strip_prefix(chocolatemusic_lib::library::COVER_PREFIX) {
                    let source: chocolatemusic_lib::library::LocalCover =
                        serde_json::from_str(json).ok()?;
                    let bytes = tokio::task::spawn_blocking(move || {
                        chocolatemusic_lib::library::embedded_cover(&source.path)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(art) = bytes.and_then(from_bytes) {
                        return Some(art);
                    }
                    source.fallback
                } else {
                    url
                };
            from_bytes(chocolatemusic_lib::download::cover_bytes(&CLIENT, &url).await?)
        });
        async move { task.await.ok().flatten() }
    }
}

#[derive(IntoElement)]
pub struct Cover {
    url: String,
    size: f32,
    round: bool,
}

pub fn cover(url: &str, size: f32, round: bool) -> Cover {
    Cover {
        url: url.to_owned(),
        size,
        round,
    }
}

pub fn artwork(url: &str, window: &mut Window, cx: &mut App) -> Arc<Image> {
    static PLACEHOLDER: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../../static/images/app_photo.png").to_vec(),
        ))
    });
    if !url.is_empty()
        && let Some(Some(image)) = window.use_asset::<Artwork>(&url.to_owned(), cx)
    {
        return image;
    }
    PLACEHOLDER.clone()
}

impl RenderOnce for Cover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let radius = px(if self.round {
            self.size / 2.
        } else if self.size == 70. {
            12.
        } else {
            self.size / 5.
        });
        img(artwork(&self.url, window, cx))
            .size(px(self.size))
            .flex_shrink_0()
            .rounded(radius)
            .object_fit(ObjectFit::Cover)
    }
}

pub fn section_title(name: &'static str, glyph: Glyph, home: bool) -> Div {
    let mut title = row()
        .h(px(30.))
        .gap(px(10.))
        .text_size(px(20.))
        .text_color(rgb(palette().normal))
        .flex_shrink_0()
        .child(
            row()
                .size(px(30.))
                .justify_center()
                .rounded(px(8.))
                .bg(rgb(palette().panel))
                .text_color(rgb(palette().icon))
                .child(match glyph {
                    Glyph::Disc3 => bi!("disc", 20.),
                    Glyph::ListMusic => bi!("music-note-list", 20.),
                    Glyph::UserRound => bi!("person", 20.),
                    _ => bi!("music-note-beamed", 20.),
                }),
        );
    if home {
        title = title
            .child(heading("为你推荐").text_color(rgb(palette().normal)))
            .child(div().h(px(25.)).w_px().bg(rgb(palette().normal)));
    } else {
        title = title.font_weight(FontWeight::BOLD);
    }
    title.child(name)
}

pub fn tags() -> Div {
    row()
        .px(px(15.))
        .h(px(44.))
        .flex_shrink_0()
        .text_size(px(16.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(palette().secondary))
        .child(div().w(px(20.)).text_center().child("#"))
        .child(div().flex_1().ml(px(85.)).child("歌曲"))
        .child(div().w(px(200.)).mr(px(15.)).child("专辑"))
        .child(div().w(px(50.)).child("时长"))
}
