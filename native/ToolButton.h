#pragma once
extern "C" bool hwp_toolbar(uint8 *, size_t);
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
      std::make_shared<BBitmap>(BRect(0, 0, IconCount * 24 - 1, 23), B_RGBA32);
  if (sheet->InitCheck() != B_OK ||
      !hwp_toolbar(static_cast<uint8 *>(sheet->Bits()), sheet->BitsLength()))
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
    float cx = floorf(b.Width() / 2), dy = down ? 1 : 0;
    SetDrawingMode(B_OP_ALPHA);
    SetBlendingMode(B_PIXEL_ALPHA, B_ALPHA_OVERLAY);
    BRect src(index * 24, 0, index * 24 + 23, 23);
    BRect dst(0, 0, 23, 23);
    dst.OffsetTo(cx - (dropdown ? 16 : 11), floorf((b.Height() - 23) / 2) + dy);
    if (sheet)
      DrawBitmap(sheet.get(), src, dst);
    if (!IsEnabled()) {
      SetBlendingMode(B_CONSTANT_ALPHA, B_ALPHA_OVERLAY);
      SetHighColor(247, 249, 253, 175);
      FillRect(dst);
    }
    if (dropdown) {
      SetDrawingMode(B_OP_COPY);
      SetHighColor(61, 87, 121);
      FillTriangle(BPoint(cx + 9, 13), BPoint(cx + 16, 13),
                   BPoint(cx + 12.5f, 17));
    }
    PopState();
  }
};
