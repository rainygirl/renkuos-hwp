#pragma once
// Colors in the native UI and on the wire use RGB. format.rs converts the
// HWP COLORREF representation when reporting the active selection.
static rgb_color InkColor(uint32 c) {
  return {uint8(c >> 16), uint8(c >> 8), uint8(c), 255};
}
class ColorGrid : public BView {
  int hover = -1;
  uint32 chosen;
  static constexpr uint32 palette[] = {
      0xff0000, 0xff8000, 0xffff00, 0x80ff00, 0x00ff00, 0x00ff80, 0x00ffff,
      0x0080ff, 0x0000ff, 0x8000ff, 0xff00ff, 0xff0080, 0xc0c0c0, 0x808080,
      0xff9999, 0xffcc99, 0xffff99, 0xccff99, 0x99ff99, 0x99ffcc, 0x99ffff,
      0x99ccff, 0x9999ff, 0xcc99ff, 0xff99ff, 0xff99cc, 0xe0e0e0, 0x404040,
      0xcc0000, 0xcc6600, 0xcccc00, 0x66cc00, 0x00cc00, 0x00cc66, 0x00cccc,
      0x0066cc, 0x0000cc, 0x6600cc, 0xcc00cc, 0xcc0066, 0x999999, 0x000000};
  BRect Swatch(int i) const {
    float x = (i % 7) * 31 + 3, y = (i / 7) * 27 + 3;
    return UiRect(x, y, x + 25, y + 21);
  }
  int Hit(BPoint p) const {
    for (int i = 0; i < 42; i++)
      if (Swatch(i).Contains(p))
        return i;
    return -1;
  }

public:
  ColorGrid(uint32 color)
      : BView(UiRect(10, 9, 227, 171), "팔레트", B_FOLLOW_NONE, B_WILL_DRAW),
        chosen(color) {
    SetViewColor(247, 249, 253);
  }
  void Draw(BRect) override {
    for (int i = 0; i < 42; i++) {
      BRect r = Swatch(i);
      SetHighColor(InkColor(palette[i]));
      FillRoundRect(r, 3, 3);
      if (i == hover || palette[i] == chosen) {
        r.InsetBy(-2, -2);
        SetHighColor(30, 78, 151);
        StrokeRoundRect(r, 4, 4);
      }
    }
  }
  void MouseMoved(BPoint p, uint32, const BMessage *) override {
    int n = Hit(p);
    if (n != hover) {
      hover = n;
      Invalidate();
    }
  }
  void MouseDown(BPoint p) override {
    int i = Hit(p);
    if (i >= 0) {
      BMessage m('pick');
      m.AddInt32("rgb", palette[i]);
      Window()->PostMessage(&m);
    }
  }
};

class ColorWindow : public BWindow {
  BMessenger editor;
  int32 op;
  BTextControl *hex;
  void Pick(int32 color) {
    BMessage m('inks');
    m.AddInt32("op", op);
    m.AddInt32("value", color);
    editor.SendMessage(&m);
    PostMessage(B_QUIT_REQUESTED);
  }

public:
  ColorWindow(BWindow *w, BPoint pt, int32 command, uint32 color)
      : BWindow(BRect(pt.x, pt.y, pt.x + Ui(237), pt.y + Ui(253)),
                command == 18 ? "글자색" : "형광펜", B_TITLED_WINDOW_LOOK,
                B_MODAL_SUBSET_WINDOW_FEEL,
                B_NOT_ZOOMABLE | B_NOT_RESIZABLE | B_CLOSE_ON_ESCAPE),
        editor(w), op(command) {
    AddToSubset(w);
    MoveOnScreen();
    auto bg = new BView(Bounds(), "색 선택", B_FOLLOW_ALL, B_WILL_DRAW);
    bg->SetViewColor(247, 249, 253);
    AddChild(bg);
    bg->AddChild(new ColorGrid(color));
    char text[12];
    snprintf(text, sizeof text, "#%06X", color & 0xffffff);
    hex = new BTextControl(UiRect(12, 178, 149, 207), "RGB", "RGB", text,
                           new BMessage('hexv'));
    hex->SetDivider(Ui(36));
    bg->AddChild(hex);
    bg->AddChild(new BButton(UiRect(159, 178, 226, 207), "apply", "적용",
                             new BMessage('hexv')));
    bg->AddChild(new BButton(UiRect(12, 215, 149, 244), "reset",
                             op == 18 ? "기본색 (검정)" : "색 없음",
                             new BMessage('none')));
    bg->AddChild(new BButton(UiRect(159, 215, 226, 244), "close", "취소",
                             new BMessage(B_QUIT_REQUESTED)));
  }
  void MessageReceived(BMessage *m) override {
    int32 v;
    switch (m->what) {
    case 'none':
      Pick(op == 18 ? 0 : 0xffffff);
      break;
    case 'pick':
      if (m->FindInt32("rgb", &v) == B_OK)
        Pick(v);
      break;
    case 'hexv': {
      const char *s = hex->Text();
      if (*s == '#')
        ++s;
      if (strlen(s) == 6 && strspn(s, "abcdefABCDEF0123456789") == 6)
        Pick(strtoul(s, nullptr, 16));
      else {
        Alert("색상은 #3366CC처럼 16진수 여섯 자리로 입력하세요.");
        hex->MakeFocus();
      }
      break;
    }
    default:
      BWindow::MessageReceived(m);
    }
  }
};

class InkButton : public BButton {
  int op;
  bool hover = false, lit = false;
  int32 color = 0;

public:
  InkButton(float x, int action, const char *hint)
      : BButton(BRect(x, 4, x + (action <= 19 ? 51 : 34), 33), hint, hint,
                new BMessage('deco'), B_FOLLOW_NONE, B_WILL_DRAW),
        op(action) {
    Message()->AddInt32("op", op);
    SetToolTip(hint);
    SetViewColor(247, 249, 253);
  }
  void Update(int32 value, bool on) {
    if (value != color || lit != on) {
      color = value;
      lit = on;
      Invalidate();
    }
  }
  void MouseMoved(BPoint p, uint32 transit, const BMessage *m) override {
    BButton::MouseMoved(p, transit, m);
    bool now = Bounds().Contains(p) && transit != B_EXITED_VIEW;
    if (hover != now) {
      hover = now;
      Invalidate();
    }
  }
  void MouseDown(BPoint p) override {
    if (op == 18 || (op == 19 && p.x >= Bounds().Width() * 33 / 51)) {
      BPoint pt(0, Bounds().bottom + 32);
      ConvertToScreen(&pt);
      (new ColorWindow(Window(), pt, op, color < 0 ? 0 : color))->Show();
      return;
    }
    BButton::MouseDown(p);
  }
  void Draw(BRect) override {
    PushState();
    SetHighColor(247, 249, 253);
    FillRect(Bounds());
    if (lit || hover || Value()) {
      SetHighColor(lit ? rgb_color{217, 232, 255, 255}
                       : rgb_color{231, 240, 255, 255});
      FillRoundRect(Bounds(), 4, 4);
      SetHighColor(150, 185, 235);
      StrokeRoundRect(Bounds(), 4, 4);
    }
    SetHighColor(lit ? rgb_color{21, 87, 193, 255}
                     : rgb_color{42, 62, 92, 255});
    float s = std::min(UiScale(), Bounds().Width() / (op < 20 ? 51.f : 34.f));
    SetOrigin(0, roundf((Bounds().Height() - 29 * s) / 2));
    SetScale(s);
    if (op == 19) {
      BPoint pts[] = {BPoint(9, 17), BPoint(20, 5), BPoint(26, 11),
                      BPoint(15, 20), BPoint(9, 20)};
      StrokePolygon(pts, 5, true);
      StrokeLine(BPoint(14, 12), BPoint(20, 16));
      FillTriangle(BPoint(8, 18), BPoint(12, 21), BPoint(6, 21));
    } else {
      SetDrawingMode(B_OP_OVER);
      SetFontSize(16);
      DrawString("가", BPoint(10, op == 18 ? 19 : 20));
      SetDrawingMode(B_OP_COPY);
      if (op >= 20) {
        float y = op == 20 ? 23 : 14;
        FillRect(BRect(7, y, 27, y + 1));
      }
    }
    if (op < 20) {
      FillTriangle(BPoint(37, 13), BPoint(45, 13), BPoint(41, 17));
      SetHighColor(194, 205, 220);
      StrokeLine(BPoint(33, 5), BPoint(33, 24));
      if (color >= 0)
        SetHighColor(InkColor(color));
      FillRect(BRect(5, 23, 28, 26));
      if (color == 0xffffff) {
        SetHighColor(164, 176, 193);
        StrokeRect(BRect(5, 23, 28, 26));
      }
    }
    PopState();
  }
};
