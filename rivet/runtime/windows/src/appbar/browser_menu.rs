//! The browser menu's ⋮ button on the top row and the study's `.browser-menu-pop` it opens, each
//! drawn on a visual of its own.

use super::*;
use crate::browser::MenuCommand;
use crate::features::browser_menu::{self as menu, ButtonView, Hit, Item, Line, MenuView};

/// The study's `.browser-menu-pop button` at 13 and its `.meta` in DM Mono at 11.
const ENTRY: Type = style("Manrope", 13.0, 400, 0.0);
const SHORTCUT: Type = style("DM Mono", 11.0, 400, 0.0);
/// Room around the menu for its shadow, in DIPs.
const REACH: f32 = 24.0;
/// The study's `.icon:disabled { opacity: .35 }`, for an entry the build has no command for.
const OFF: f32 = 0.35;
/// The glyph sizes of the study's `.g` on the row and of `.browser-menu-pop button .g`.
const BUTTON_GLYPH: f32 = 16.0;
const ENTRY_GLYPH: f32 = 14.0;
const ZOOM_GLYPH: f32 = 12.0;

impl Appbar {
    /// Shows the browser menu button and, while it is open, its menu. `None` removes both.
    pub(crate) unsafe fn update_browser_menu(
        &mut self,
        view: Option<&menu::View>,
        dpi: u32,
    ) -> Result<()> {
        self.update_menu_button(view.map(|view| &view.button), dpi)?;
        self.update_menu_card(view.and_then(|view| view.menu.as_ref()), dpi)
    }

    unsafe fn update_menu_button(&mut self, view: Option<&ButtonView>, dpi: u32) -> Result<()> {
        let Some(view) = view else {
            if self.menu_button_painted.take().is_some() {
                self.menu_button.SetContent(None)?;
                return self.device.Commit();
            }
            return Ok(());
        };
        let [x, y, width, height] = view.area;
        self.menu_button.SetOffsetX2(x.round())?;
        self.menu_button.SetOffsetY2(y.round())?;
        if self.menu_button_painted.as_ref() == Some(&(view.clone(), dpi)) {
            return self.device.Commit();
        }
        let (width, height) = (width.round() as i32, height.round() as i32);
        if width <= 0 || height <= 0 {
            return Ok(());
        }
        let scale = dpi as f32 / 96.0;
        let surface = self.device.CreateSurface(
            width as u32,
            height as u32,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        let mut offset = POINT::default();
        let context: ID2D1DeviceContext = surface.BeginDraw(None, &mut offset)?;
        context.SetDpi(dpi as f32, dpi as f32);
        context.SetTransform(&Matrix3x2::translation(
            offset.x as f32 / scale,
            offset.y as f32 / scale,
        ));
        context.Clear(Some(&rgba(WHITE, 0.0)));
        let canvas = Canvas {
            context: &context,
            dwrite: &self.dwrite,
            fonts: &self.fonts,
        };
        let area = rect(0.0, 0.0, width as f32 / scale, height as f32 / scale);
        // The study's `.icon`, with the dark row's `.toolbar.dev .icon` in developer mode.
        let (lit, ink) = if view.dark {
            (rgba(WHITE, 0.09), if view.lit { WHITE } else { 0xc4c7ce })
        } else {
            (rgba(INK, 0.06), if view.lit { INK } else { SOFT_INK })
        };
        let draw = || -> Result<()> {
            if view.lit {
                canvas.fill_rounded(area, 8.0, lit)?;
            }
            // `.icon.browser-menu .g { transform: rotate(90deg) }`: the More glyph stood upright.
            canvas.icon_turned('\u{E712}', area, BUTTON_GLYPH, ink)
        };
        // The row of a split's page that is not focused is faded, and its button with it.
        let result = if view.faded {
            canvas.with_opacity(crate::features::split::row_ink_opacity(false), draw)
        } else {
            draw()
        };
        surface.EndDraw()?;
        result?;
        self.menu_button.SetContent(&surface)?;
        self.menu_button_painted = Some((view.clone(), dpi));
        self.device.Commit()
    }

    unsafe fn update_menu_card(&mut self, view: Option<&MenuView>, dpi: u32) -> Result<()> {
        let Some(view) = view else {
            if self.menu_card_painted.take().is_some() {
                self.menu_card.SetContent(None)?;
                return self.device.Commit();
            }
            return Ok(());
        };
        let scale = dpi as f32 / 96.0;
        let pad = (REACH * scale).ceil();
        let [x, y, width, height] = view.area;
        if self.menu_card_painted.is_none() {
            // Other parts of the window's surface, such as the Sidebar's rail, are added to the tree
            // later, so the menu goes on top of them each time it opens.
            self.root.RemoveVisual(&self.menu_card)?;
            self.root
                .AddVisual(&self.menu_card, true, None::<&IDCompositionVisual>)?;
        }
        self.menu_card.SetOffsetX2((x - pad).round())?;
        self.menu_card.SetOffsetY2((y - pad).round())?;
        if self.menu_card_painted.as_ref() == Some(&(view.clone(), dpi)) {
            return self.device.Commit();
        }
        let surface_width = (width + 2.0 * pad).round() as i32;
        let surface_height = (height + 2.0 * pad).round() as i32;
        if surface_width <= 0 || surface_height <= 0 || width <= 0.0 {
            return Ok(());
        }
        let surface = self.device.CreateSurface(
            surface_width as u32,
            surface_height as u32,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        let mut offset = POINT::default();
        let context: ID2D1DeviceContext = surface.BeginDraw(None, &mut offset)?;
        context.SetDpi(dpi as f32, dpi as f32);
        context.SetTransform(&Matrix3x2::translation(
            offset.x as f32 / scale,
            offset.y as f32 / scale,
        ));
        context.Clear(Some(&rgba(WHITE, 0.0)));
        let canvas = Canvas {
            context: &context,
            dwrite: &self.dwrite,
            fonts: &self.fonts,
        };
        let p = pad / scale;
        let (w, h) = (width / scale, height / scale);
        let draw = || -> Result<()> {
            let card = rect(p, p, w, h);
            // `box-shadow: 0 0 0 1px rgba(0,0,0,.06), 0 18px 48px rgba(40,28,30,.22)`.
            canvas.outer_shadow(card, menu::RADIUS, REACH - 4.0)?;
            canvas.fill_rounded(card, menu::RADIUS, rgba(PAPER, 1.0))?;
            canvas.ring(card, menu::RADIUS, rgba(0x000000, 0.06))?;
            for (line, top, _) in menu::lines() {
                let top = p + top;
                match line {
                    // `hr { border-top: 1px solid var(--hairline); margin: 5px 4px }`.
                    Line::Rule => canvas.fill(
                        rect(
                            p + menu::PAD + 4.0,
                            top + 5.0,
                            w - 2.0 * menu::PAD - 8.0,
                            1.0,
                        ),
                        HAIRLINE,
                    )?,
                    Line::Item(item) => canvas.menu_entry(item, p, top, w, view)?,
                }
            }
            Ok(())
        };
        let result = draw();
        surface.EndDraw()?;
        result?;
        self.menu_card.SetContent(&surface)?;
        self.menu_card_painted = Some((view.clone(), dpi));
        self.device.Commit()
    }
}

impl Canvas<'_> {
    /// A Segoe Fluent icon turned a quarter clockwise about the centre of its box.
    unsafe fn icon_turned(&self, glyph: char, area: D2D_RECT_F, size: f32, rgb: u32) -> Result<()> {
        let mut original = Matrix3x2::default();
        self.context.GetTransform(&mut original);
        let centre = Vector2 {
            X: (area.left + area.right) / 2.0,
            Y: (area.top + area.bottom) / 2.0,
        };
        self.context
            .SetTransform(&(Matrix3x2::rotation_around(90.0, centre) * original));
        let result = self.icon(glyph, area, size, rgb);
        self.context.SetTransform(&original);
        result
    }

    /// One entry of the menu, the row starting at `top` of a menu whose left edge is `left` and
    /// which is `w` DIPs wide.
    unsafe fn menu_entry(
        &self,
        item: Item,
        left: f32,
        top: f32,
        w: f32,
        view: &MenuView,
    ) -> Result<()> {
        let off = menu::item_off(item, &view.off);
        let row = rect(left + menu::PAD, top, w - 2.0 * menu::PAD, menu::ROW);
        let glyph_x = left + menu::PAD + menu::ITEM_PAD;
        let text_x = glyph_x + menu::GLYPH + menu::GLYPH_GAP;
        let text_end = left + w - menu::PAD - menu::ITEM_PAD;
        let draw = || -> Result<()> {
            // `.browser-menu-pop button:hover { background: rgba(31,32,36,.06) }`. The zoom row
            // is lit only on its buttons.
            if !off && item != Item::Zoom && view.hover == Some(Hit::Item(item)) {
                self.fill_rounded(row, menu::ITEM_RADIUS, rgba(INK, 0.06))?;
            }
            self.icon(
                item.glyph(),
                rect(glyph_x, top, menu::GLYPH, menu::ROW),
                ENTRY_GLYPH,
                SOFT_INK,
            )?;
            let room = rect(text_x, top, (text_end - text_x).max(0.0), menu::ROW);
            self.text(ENTRY, room, item.label(), INK, false)?;
            if item == Item::Zoom {
                for (command, [bx, by, bw, bh]) in menu::zoom_boxes() {
                    self.zoom_button(command, rect(left + bx, top + by, bw, bh), off, view)?;
                }
            } else if !item.shortcut().is_empty() {
                self.text(SHORTCUT, room, item.shortcut(), MUTED, true)?;
            }
            Ok(())
        };
        if off {
            self.with_opacity(OFF, draw)
        } else {
            draw()
        }
    }

    /// A button of the zoom row. A row already drawn off is not faded twice.
    unsafe fn zoom_button(
        &self,
        command: MenuCommand,
        area: D2D_RECT_F,
        row_off: bool,
        view: &MenuView,
    ) -> Result<()> {
        let off = view.off.contains(&command);
        let draw = || -> Result<()> {
            if !off && view.hover == Some(Hit::Zoom(command)) {
                self.fill_rounded(area, 6.0, rgba(INK, 0.06))?;
            }
            self.icon(menu::zoom_glyph(command), area, ZOOM_GLYPH, SOFT_INK)
        };
        if off && !row_off {
            self.with_opacity(OFF, draw)
        } else {
            draw()
        }
    }
}
