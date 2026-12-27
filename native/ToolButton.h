#pragma once
// R Retina sets the plain system font to 12, 18 or 24 points.
static float UiScale() {
  static const float scale = std::clamp(be_plain_font->Size() / 12.f, 1.f, 2.f);
  return scale;
}
static float Ui(float value) { return roundf(value * UiScale()); }
static BRect ScaledRect(float s, float l, float t, float r, float b) {
  return BRect(roundf(l * s), roundf(t * s), roundf(r * s), roundf(b * s));
}
static BRect UiRect(float l, float t, float r, float b) {
  return ScaledRect(UiScale(), l, t, r, b);
}
// Contextual bars share the editor width. Preserve the full system line
// height even if buttons have to be spaced more tightly.
static BRect RowRect(float s, float l, float t, float r, float b) {
  return BRect(roundf(l * s), Ui(t), roundf(r * s), Ui(b));
}
static float PanelScale(float width, float height) {
  BRect screen = BScreen().Frame();
  return std::clamp(std::min((screen.Width() - 32) / width,
                             (screen.Height() - Ui(42)) / height),
                    1.f, UiScale());
}
static int IconSide() { return int(Ui(24)); }
extern "C" bool hwp_toolbar(uint8 *, size_t, uint32);
// Indices in the shared 24 px SVG strip.
enum IconIndex {
  PictureIcon = 15,
  HeaderIcon = 23,
  FooterIcon,
  NumberIcon,
  ResizeIcon,
  FieldIcon,
  EraserIcon,
  TrashIcon,
  CancelIcon,
  FinishIcon,
  RowPlus,
  ColumnPlus,
  RowMinus,
  ColumnMinus,
  MergeIcon,
  UnmergeIcon,
  SplitIcon,
  EvenWidth,
  EvenHeight,
  SumIcon,
  FindIcon,
  ReplaceIcon,
  ReplaceAllIcon,
  IconCount
};
// Release the bitmap with the last button, while app_server is connected.
static std::shared_ptr<BBitmap> Icons() {
  static std::weak_ptr<BBitmap> cache;
  if (auto icons = cache.lock())
    return icons;
  auto sheet =
      std::make_shared<BBitmap>(BRect(0, 0, IconCount * IconSide() - 1, IconSide() - 1), B_RGBA32);
  if (sheet->InitCheck() != B_OK ||
      !hwp_toolbar(static_cast<uint8 *>(sheet->Bits()), sheet->BitsLength(), IconSide()))
    return {};
  cache = sheet;
  return sheet;
}
class ToolButton : public BButton {
  std::shared_ptr<BBitmap> sheet;
  int index;
  bool hover = false, dropdown = false;

public:
  ToolButton(BRect r, int icon, const char *name, uint32 action,
             const char *hint, uint32 follow = B_FOLLOW_NONE, bool menu = false)
      : BButton(r, name, name, new BMessage(action), follow,
                B_WILL_DRAW | B_FULL_UPDATE_ON_RESIZE),
        sheet(Icons()), index(icon), dropdown(menu) {
    SetToolTip(hint);
    SetViewColor(247, 249, 253);
  }
  void MouseMoved(BPoint p, uint32 transit, const BMessage *m) override {
    BButton::MouseMoved(p, transit, m);
    bool now = Bounds().Contains(p) && transit != B_EXITED_VIEW;
    if (now != hover) {
      hover = now;
      Invalidate();
    }
  }
  void Draw(BRect) override {
    BRect b = Bounds();
    bool down = IsEnabled() && Value() == B_CONTROL_ON;
    PushState();
    SetDrawingMode(B_OP_COPY);
    SetHighColor(247, 249, 253);
    FillRect(b);
    if (IsEnabled() && (hover || down || IsFocus())) {
      SetHighColor(down ? rgb_color{200, 223, 255, 255}
                        : rgb_color{227, 239, 255, 255});
      FillRoundRect(b, 5, 5);
      SetHighColor(163, 198, 245);
      StrokeRoundRect(b, 5, 5);
    }
    float dy = down ? 1 : 0;
    SetDrawingMode(B_OP_ALPHA);
    SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
    int cell = IconSide();
    BRect src(index * cell, 0, (index + 1) * cell - 1, cell - 1);
    float side = std::min({float(cell), b.Height() - 2,
                           b.Width() - (dropdown ? Ui(12) : 2)});
    if (side < 1) { PopState(); return; }
    BRect dst(0, 0, side - 1, side - 1);
    dst.OffsetTo(floorf((b.Width() + 1 - side) / 2) - (dropdown ? Ui(5) : 0),
                 floorf((b.Height() + 1 - side) / 2) + dy);
    if (sheet)
      DrawBitmap(sheet.get(), src, dst, B_FILTER_BITMAP_BILINEAR);
    if (!IsEnabled()) {
      SetBlendingMode(B_CONSTANT_ALPHA, B_ALPHA_OVERLAY);
      SetHighColor(247, 249, 253, 175);
      FillRect(dst);
    }
    if (dropdown) {
      SetDrawingMode(B_OP_COPY);
      SetHighColor(61, 87, 121);
      float x = b.right - Ui(8), y = b.Height() / 2;
      FillTriangle(BPoint(x - Ui(3), y - Ui(2)), BPoint(x + Ui(3), y - Ui(2)),
                   BPoint(x, y + Ui(2)));
    }
    PopState();
  }
};
