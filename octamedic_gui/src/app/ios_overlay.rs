//! Touch overlay for iOS, drawn in the bars beside the screen: a split
//! letter keyboard, SPACE/ENTER/ESC, a CLICK button, and a joystick
//! that moves the pointer. Direct touches on the screen keep working.

use ggez::{
    Context, GameResult,
    graphics::{
        Canvas, Color, DrawMode, DrawParam, Drawable, FontData, Mesh, Rect, Text, TextFragment,
    },
};
use rustuition::{
    palette::{IntuitionColorPalette, Pen},
    screen::Viewport,
};

use crate::framework::keys::{KeyCode, KeyMods};

const FONT: &[u8] = include_bytes!("../../../rustuition/assets/fonts/AmigaTopazUnicodeRus.ttf");

// split keyboard: the bottom four rows are the two piano octaves,
// higher notes higher up, so each octave's upper half sits above its
// lower half (5t6y7u over q2w3er, gbhnjm over zsxdcv); the remaining
// characters fill the top two rows
const LEFT_KEYS: [[(KeyCode, char); 3]; 6] = [
    [(KeyCode::Key1, '1'), (KeyCode::Key4, '4'), (KeyCode::Key8, '8')],
    [(KeyCode::I, 'i'), (KeyCode::F, 'f'), (KeyCode::K, 'k')],
    [(KeyCode::Key5, '5'), (KeyCode::T, 't'), (KeyCode::Key6, '6')],
    [(KeyCode::Q, 'q'), (KeyCode::Key2, '2'), (KeyCode::W, 'w')],
    [(KeyCode::G, 'g'), (KeyCode::B, 'b'), (KeyCode::H, 'h')],
    [(KeyCode::Z, 'z'), (KeyCode::S, 's'), (KeyCode::X, 'x')],
];
const RIGHT_KEYS: [[(KeyCode, char); 3]; 6] = [
    [(KeyCode::Key9, '9'), (KeyCode::Key0, '0'), (KeyCode::A, 'a')],
    [(KeyCode::L, 'l'), (KeyCode::O, 'o'), (KeyCode::P, 'p')],
    [(KeyCode::Y, 'y'), (KeyCode::Key7, '7'), (KeyCode::U, 'u')],
    [(KeyCode::Key3, '3'), (KeyCode::E, 'e'), (KeyCode::R, 'r')],
    [(KeyCode::N, 'n'), (KeyCode::J, 'j'), (KeyCode::M, 'm')],
    [(KeyCode::D, 'd'), (KeyCode::C, 'c'), (KeyCode::V, 'v')],
];

// colours come from the song's palette: white piano keys take the
// SHINE pen, black piano keys SHADOW, everything else FILL, and
// labels BACKGROUND (SHINE on the dark keys)
// screen pixels per frame at full stick deflection
const STICK_SPEED: f32 = 6.0;
// a stick touch shorter than this, staying near where it landed,
// counts as a tap and clicks
const TAP_MAX_MS: u128 = 300;
const TAP_MAX_TRAVEL: f32 = 0.25;

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    // key, text character if the key types one, modifiers
    Key(KeyCode, Option<char>, KeyMods),
    Stick,
}

struct Zone {
    rect: Rect,
    action: Action,
    mesh: Mesh,
    label: Text,
}

pub struct Overlay {
    zones: Vec<Zone>,
    stick_base: Mesh,
    stick_knob: Mesh,
    stick_center: [f32; 2],
    stick_radius: f32,
    // stick deflection, -1..1 each way, while a touch holds it
    pub stick: Option<[f32; 2]>,
    // sub-pixel stick movement carried between frames
    carry: [f32; 2],
    // deflection eased toward the touch, so speed changes smoothly
    smoothed: [f32; 2],
    // where and when the current stick touch landed, and how far it
    // has travelled, for tap detection
    stick_touch: Option<([f32; 2], std::time::Instant, f32)>,
    // palette pens 0-3 as ggez colours, for the stick tints
    colors: [Color; 4],
    laid_out_for: [f32; 4],
    laid_out_palette: [u16; 4],
}

impl Overlay {
    pub fn new(ctx: &mut Context) -> GameResult<Self> {
        ctx.gfx.add_font("overlay", FontData::from_slice(FONT)?);
        let stick_base = Mesh::new_circle(
            ctx,
            DrawMode::fill(),
            [0.0, 0.0],
            1.0,
            0.05,
            Color::WHITE,
        )?;
        let stick_knob = Mesh::new_circle(
            ctx,
            DrawMode::fill(),
            [0.0, 0.0],
            1.0,
            0.05,
            Color::WHITE,
        )?;
        return Ok(Self {
            zones: Vec::new(),
            stick_base,
            stick_knob,
            stick_center: [0.0, 0.0],
            stick_radius: 0.0,
            stick: None,
            carry: [0.0, 0.0],
            smoothed: [0.0, 0.0],
            stick_touch: None,
            colors: [Color::BLACK, Color::WHITE, Color::BLACK, Color::WHITE],
            laid_out_for: [0.0; 4],
            laid_out_palette: [0; 4],
        });
    }

    fn layout(
        &mut self,
        ctx: &mut Context,
        drawable: [f32; 2],
        viewport: Viewport,
        palette: &IntuitionColorPalette,
    ) {
        let key = [drawable[0], drawable[1], viewport.x, viewport.w];
        let palette_key = [
            palette.get(Pen::BACKGROUND).0,
            palette.get(Pen::SHINE).0,
            palette.get(Pen::SHADOW).0,
            palette.get(Pen::FILL).0,
        ];
        if key == self.laid_out_for && palette_key == self.laid_out_palette {
            return;
        }
        self.laid_out_for = key;
        self.laid_out_palette = palette_key;
        self.colors = [
            pen_color(palette, Pen::BACKGROUND),
            pen_color(palette, Pen::SHINE),
            pen_color(palette, Pen::SHADOW),
            pen_color(palette, Pen::FILL),
        ];
        let colors = self.colors;
        self.zones.clear();
        let [width, height] = drawable;
        // both bars get the smaller side's safe width, so the notch
        // side does not stretch under the notch
        let [safe_left, safe_right] = crate::ios_scene::safe_insets();
        let left_avail = viewport.x - safe_left;
        let right_x = viewport.x + viewport.w;
        let right_avail = width - safe_right - right_x;
        let side_w = left_avail.min(right_avail);
        if side_w < 150.0 {
            self.stick_radius = 0.0;
            return;
        }
        let left_x = viewport.x - side_w;
        let left_w = side_w;
        let right_w = side_w;
        let gap = 8.0;
        let key_h = (height * 0.60) / 6.0;
        let add_keys = |zones: &mut Vec<Zone>, x0: f32, w: f32, keys: &[[(KeyCode, char); 3]; 6]| {
            let key_w = (w - gap * 4.0) / 3.0;
            for (row, line) in keys.iter().enumerate() {
                for (col, &(code, ch)) in line.iter().enumerate() {
                    let rect = Rect::new(
                        x0 + gap + col as f32 * (key_w + gap),
                        gap + row as f32 * key_h,
                        key_w,
                        key_h - gap,
                    );
                    if let Ok(mesh) =
                        Mesh::new_rectangle(ctx, DrawMode::fill(), rect, key_color(ch, &colors))
                    {
                        zones.push(Zone {
                            rect,
                            action: Action::Key(code, Some(ch), KeyMods::NONE),
                            mesh,
                            label: label_with_color(
                                &ch.to_uppercase().to_string(),
                                key_h * 0.45,
                                key_label_color(ch, &colors),
                            ),
                        });
                    }
                }
            }
        };
        add_keys(&mut self.zones, left_x, left_w, &LEFT_KEYS);
        add_keys(&mut self.zones, right_x, right_w, &RIGHT_KEYS);

        // the last key row ends at 6 * key_h (its rect is key_h - gap tall)
        let keys_bottom = 6.0 * key_h;
        let row_h = (height - keys_bottom - gap * 5.0) / 4.0;
        let button = |zones: &mut Vec<Zone>, rect: Rect, action: Action, text: &str| {
            if let Ok(mesh) = Mesh::new_rectangle(ctx, DrawMode::fill(), rect, colors[3]) {
                zones.push(Zone {
                    rect,
                    action,
                    mesh,
                    label: label_with_color(text, row_h * 0.35, colors[0]),
                });
            }
        };
        // left: SPACE, then ESC/DEL/BCS, TAB/UP/RET, LEFT/DOWN/RIGHT
        button(
            &mut self.zones,
            Rect::new(left_x + gap, keys_bottom + gap, left_w - gap * 2.0, row_h),
            Action::Key(KeyCode::Space, Some(' '), KeyMods::NONE),
            "SPACE",
        );
        let key_w = (left_w - gap * 4.0) / 3.0;
        for (row, line) in [
            [
                (KeyCode::Escape, None, "ESC"),
                (KeyCode::Delete, None, "DEL"),
                (KeyCode::Back, None, "BCS"),
            ],
            [
                (KeyCode::Tab, None, "TAB"),
                (KeyCode::Up, None, "UP"),
                (KeyCode::Return, Some('\n'), "RET"),
            ],
            [
                (KeyCode::Left, None, "LEFT"),
                (KeyCode::Down, None, "DOWN"),
                (KeyCode::Right, None, "RIGHT"),
            ],
        ]
        .into_iter()
        .enumerate()
        {
            for (col, (code, ch, text)) in line.into_iter().enumerate() {
                button(
                    &mut self.zones,
                    Rect::new(
                        left_x + gap + col as f32 * (key_w + gap),
                        keys_bottom + gap + (row + 1) as f32 * (row_h + gap),
                        key_w,
                        row_h,
                    ),
                    Action::Key(code, ch, KeyMods::NONE),
                    text,
                );
            }
        }
        // right, where CLICK was: UNDO/REDO; a tap on the stick clicks
        let half_w = (right_w - gap * 3.0) / 2.0;
        for (index, (code, text)) in [(KeyCode::Z, "UNDO"), (KeyCode::Y, "REDO")]
            .into_iter()
            .enumerate()
        {
            button(
                &mut self.zones,
                Rect::new(
                    right_x + gap + index as f32 * (half_w + gap),
                    keys_bottom + gap,
                    half_w,
                    row_h,
                ),
                Action::Key(code, None, KeyMods::CTRL),
                text,
            );
        }
        let stick_top = keys_bottom + gap + row_h + gap;
        self.stick_radius = (right_w.min(height - stick_top - gap) / 2.0 - gap).max(0.0);
        self.stick_center = [
            right_x + right_w / 2.0,
            stick_top + self.stick_radius,
        ];
        self.zones.push(Zone {
            rect: Rect::new(
                self.stick_center[0] - self.stick_radius,
                self.stick_center[1] - self.stick_radius,
                self.stick_radius * 2.0,
                self.stick_radius * 2.0,
            ),
            action: Action::Stick,
            mesh: Mesh::new_rectangle(
                ctx,
                DrawMode::fill(),
                Rect::new(0.0, 0.0, 1.0, 1.0),
                Color::new(0.0, 0.0, 0.0, 0.0),
            )
            .expect("empty mesh"),
            label: label("", 1.0),
        });
    }

    /// The action under a window position, if the overlay owns it.
    pub fn press(
        &mut self,
        ctx: &mut Context,
        drawable: [f32; 2],
        viewport: Viewport,
        palette: &IntuitionColorPalette,
        pos: [f32; 2],
    ) -> Option<Action> {
        self.layout(ctx, drawable, viewport, palette);
        for zone in &self.zones {
            if zone.rect.contains(pos) {
                match zone.action {
                    Action::Stick => {
                        self.stick = Some(self.deflection(pos));
                        self.stick_touch = Some((pos, std::time::Instant::now(), 0.0));
                    }
                    Action::Key(..) => {}
                }
                return Some(zone.action);
            }
        }
        return None;
    }

    pub fn drag(&mut self, pos: [f32; 2]) {
        if self.stick.is_some() {
            self.stick = Some(self.deflection(pos));
            if let Some((start, _, travel)) = &mut self.stick_touch {
                let dx = pos[0] - start[0];
                let dy = pos[1] - start[1];
                *travel = travel.max((dx * dx + dy * dy).sqrt());
            }
        }
    }

    /// Ends the current touch. Returns true when the stick touch was
    /// a tap: short, and the finger stayed near where it landed.
    pub fn release(&mut self) -> bool {
        let tapped = match self.stick_touch.take() {
            Some((_, started, travel)) => {
                started.elapsed().as_millis() < TAP_MAX_MS
                    && travel < self.stick_radius * TAP_MAX_TRAVEL
            }
            None => false,
        };
        self.stick = None;
        return tapped;
    }

    fn deflection(&self, pos: [f32; 2]) -> [f32; 2] {
        if self.stick_radius <= 0.0 {
            return [0.0, 0.0];
        }
        let dx = (pos[0] - self.stick_center[0]) / self.stick_radius;
        let dy = (pos[1] - self.stick_center[1]) / self.stick_radius;
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1.0 {
            return [dx / len, dy / len];
        }
        return [dx, dy];
    }

    /// Pointer movement for one frame of stick deflection, in screen
    /// pixels. Squared response: half deflection moves at the old
    /// top speed, full deflection reaches the new one.
    pub fn stick_step(&mut self) -> [f32; 2] {
        let target = self.stick.unwrap_or([0.0, 0.0]);
        self.smoothed = [
            self.smoothed[0] + (target[0] - self.smoothed[0]) * 0.35,
            self.smoothed[1] + (target[1] - self.smoothed[1]) * 0.35,
        ];
        let [x, y] = self.smoothed;
        let magnitude = (x * x + y * y).sqrt();
        let step = if magnitude < 0.01 {
            [0.0, 0.0]
        } else {
            let speed = magnitude * magnitude * STICK_SPEED;
            [x / magnitude * speed, y / magnitude * speed]
        };
        let total = [step[0] + self.carry[0], step[1] + self.carry[1]];
        let whole = [total[0].trunc(), total[1].trunc()];
        self.carry = [total[0] - whole[0], total[1] - whole[1]];
        return whole;
    }

    pub fn draw(
        &mut self,
        ctx: &mut Context,
        canvas: &mut Canvas,
        drawable: [f32; 2],
        viewport: Viewport,
        palette: &IntuitionColorPalette,
    ) {
        self.layout(ctx, drawable, viewport, palette);
        for zone in &self.zones {
            if zone.action == Action::Stick {
                continue;
            }
            canvas.draw(&zone.mesh, DrawParam::default());
            let dims = zone.label.dimensions(ctx).unwrap_or_default();
            let (tw, th) = (dims.w, dims.h);
            canvas.draw(
                &zone.label,
                DrawParam::default().dest([
                    zone.rect.x + (zone.rect.w - tw) / 2.0,
                    zone.rect.y + (zone.rect.h - th) / 2.0,
                ]),
            );
        }
        if self.stick_radius > 0.0 {
            canvas.draw(
                &self.stick_base,
                DrawParam::default()
                    .dest(self.stick_center)
                    .scale([self.stick_radius, self.stick_radius])
                    .color(self.colors[2]),
            );
            let [dx, dy] = self.stick.unwrap_or([0.0, 0.0]);
            let knob_r = self.stick_radius * 0.35;
            canvas.draw(
                &self.stick_knob,
                DrawParam::default()
                    .dest([
                        self.stick_center[0] + dx * self.stick_radius * 0.6,
                        self.stick_center[1] + dy * self.stick_radius * 0.6,
                    ])
                    .scale([knob_r, knob_r])
                    .color(self.colors[1]),
            );
        }
    }
}

fn label(text: &str, size: f32) -> Text {
    return label_with_color(text, size, Color::WHITE);
}

fn label_with_color(text: &str, size: f32, color: Color) -> Text {
    return Text::new(
        TextFragment::new(text)
            .font("overlay")
            .scale(size)
            .color(color),
    );
}

fn pen_color(palette: &IntuitionColorPalette, pen: Pen) -> Color {
    let color = palette.get(pen).to_rgba();
    return Color::from_rgba(color.r, color.g, color.b, color.a);
}

// colors are palette pens 0-3: BACKGROUND, SHINE, SHADOW, FILL
fn key_color(ch: char, colors: &[Color; 4]) -> Color {
    return match ch {
        // sharps in the two piano octaves
        '2' | '3' | '5' | '6' | '7' | 's' | 'd' | 'g' | 'h' | 'j' => colors[2],
        // naturals in the two piano octaves, plus i, the C above the top one
        'q' | 'w' | 'e' | 'r' | 't' | 'y' | 'u' | 'i' | 'z' | 'x' | 'c' | 'v' | 'b' | 'n'
        | 'm' => colors[1],
        _ => colors[3],
    };
}

fn key_label_color(ch: char, colors: &[Color; 4]) -> Color {
    return match ch {
        // dark keys get the light pen, the rest the dark one
        '2' | '3' | '5' | '6' | '7' | 's' | 'd' | 'g' | 'h' | 'j' => colors[1],
        _ => colors[0],
    };
}
