//! 修改 DEFAULT 即可选择配色。也可以用 cargo run --features modern 临时切换。
//! 颜色值为 0xRRGGBB。渐变由起止两个色值组成，两个值相等即为纯色。

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: u32,
    pub panel: u32,
    pub sidebar: [u32; 2],
    pub player: [u32; 2],
    pub floating: u32,
    pub selected: [u32; 2],
    pub accent: [u32; 2],
    pub normal: u32,
    pub icon: u32,
    pub music_name: u32,
    pub secondary: u32,
    pub playback_icon: u32,
    pub play_all: u32,
    pub progress: u32,
    pub track: u32,
    pub heart: u32,
    pub disabled: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub outline: u32,
    pub divider: u32,
    pub selection: u32,
    pub selection_line: u32,
    pub stage: [u32; 4],
    pub skeleton: [u32; 2],
    pub lyrics: u32,
    pub lyric_active: u32,
    pub overlay: u32,
    pub success: u32,
    pub white: u32,
}

pub const ORIGINAL: Palette = Palette {
    background: 0xffffff,
    panel: 0xf0f0f0,
    sidebar: [0xf0f0f0; 2],
    player: [0xf0f0f0; 2],
    floating: 0xe6e6e6,
    selected: [0xdcecfb; 2],
    accent: [0x0673da; 2],
    normal: 0x000000,
    icon: 0x505050,
    music_name: 0x333333,
    secondary: 0x666666,
    playback_icon: 0x000000,
    play_all: 0x64afff,
    progress: 0x95cffd,
    track: 0xd9d9d9,
    heart: 0xff5f57,
    disabled: 0xe0e0e0,
    border: 0xeeeeee,
    text: 0x18243a,
    muted: 0x63728a,
    outline: 0xdae5f2,
    divider: 0xdfe8f2,
    selection: 0xe8f5ff,
    selection_line: 0xb8d6f4,
    stage: [0x147fc0, 0xc82c36, 0x1769aa, 0x26334a],
    skeleton: [0xe4e8ee, 0xeff2f6],
    lyrics: 0xcccccc,
    lyric_active: 0xffffff,
    overlay: 0x000000,
    success: 0x6fd19c,
    white: 0xffffff,
};

pub const MODERN: Palette = Palette {
    panel: 0xf1f5fc,
    sidebar: [0xf0f5ff, 0xf6f7fc],
    player: [0xedf5ff, 0xf2f0ff],
    floating: 0xe6eefb,
    selected: [0xd6e6ff, 0xe6e9ff],
    accent: [0x2856c9, 0x5264da],
    normal: 0x19294c,
    icon: 0x19294c,
    music_name: 0x19294c,
    secondary: 0x61708b,
    playback_icon: 0x19294c,
    play_all: 0x2856c9,
    progress: 0x5985ee,
    track: 0xd4dff6,
    heart: 0xe44868,
    disabled: 0xc4cee0,
    border: 0xe1e9f7,
    text: 0x19294c,
    muted: 0x61708b,
    outline: 0xdce5f6,
    divider: 0xe1e9f7,
    selection: 0xdfeaff,
    selection_line: 0xb2c3e7,
    skeleton: [0xdfe9f8, 0xe9eafa],
    lyrics: 0xb9c9ec,
    ..ORIGINAL
};

// 默认配色。把 ORIGINAL 改成 MODERN 即可将蓝紫版设为默认。
pub const DEFAULT: Palette = ORIGINAL;
pub const COLOR: Palette = if cfg!(feature = "modern") {
    MODERN
} else {
    DEFAULT
};

pub const INK: u32 = COLOR.music_name;
pub const SOFT: u32 = COLOR.secondary;
pub const BLUE: u32 = COLOR.accent[0];
pub const ICE: u32 = COLOR.selection;
pub const WASH: u32 = COLOR.panel;
pub const LINE: u32 = COLOR.border;
pub const RED: u32 = COLOR.heart;
pub const TRACK: u32 = COLOR.progress;
