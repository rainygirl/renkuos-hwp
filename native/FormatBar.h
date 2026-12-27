#pragma once
#include "Ink.h"
// The order is shared with format::ALIGN. An unmarked group means mixed
// alignment.
static constexpr const char *alignmentNames[] = {"왼쪽", "가운데", "오른쪽",
                                                 "양쪽", "배분",   "나눔"};

class AlignButton : public BButton {
  int type;
  bool selected = false, hover = false;

public:
  AlignButton(float x, int n)
      : BButton(BRect(x, 4, x + 73, 33), alignmentNames[n], alignmentNames[n],
                new BMessage('algn'), B_FOLLOW_NONE, B_WILL_DRAW),
        type(n) {
    Message()->AddInt32("align", n);
    SetViewColor(247, 249, 253);
    string hint = string(Label()) + " 정렬";
    SetToolTip(hint.c_str());
  }
  void Current(int n) {
    if (selected != (type == n)) {
      selected = type == n;
      Invalidate();
    }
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
    PushState();
    bool lit = selected || Value() == B_CONTROL_ON;
    SetHighColor(247, 249, 253);
    FillRect(Bounds());
    if (lit || hover) {
      SetHighColor(lit ? rgb_color{217, 232, 255, 255}
                       : rgb_color{231, 240, 255, 255});
      FillRoundRect(Bounds(), 4, 4);
      SetHighColor(lit ? rgb_color{127, 173, 239, 255}
                       : rgb_color{193, 214, 242, 255});
      StrokeRoundRect(Bounds(), 4, 4);
    }
    SetHighColor(lit ? rgb_color{21, 87, 193, 255}
                     : rgb_color{66, 87, 115, 255});
    const float scale = std::min(UiScale(), (Bounds().Width() - 3) / 16);
    float wButton = Bounds().Width(), hButton = Bounds().Height();
    SetScale(scale);
    float start = floorf((wButton / scale - 15) / 2);
    for (int row = 0; row < 4; row++) {
      float y = (hButton / scale - 14) / 2 + row * 4;
      if (type >= 4 && (type == 4 || row != 3)) {
        for (int j = 0; j < 3; ++j)
          FillRect(BRect(start + 6 * j, y, start + 3 + 6 * j, y + 1));
      } else {
        float w = (type == 3   ? (row == 3 ? 10 : 15)
                   : type == 5 ? 8
                   : row % 2   ? 9
                               : 15);
        float x = start + (type == 2 ? 15 - w : type == 1 ? (15 - w) / 2 : 0);
        FillRect(BRect(x, y, x + w, y + 1));
      }
    }
    PopState();
  }
};

class SpacingArrow : public BButton {
  bool down;

public:
  SpacingArrow(float right, bool lower)
      : BButton(BRect(right - 40, 4 + lower * 16, right - 12, 17 + lower * 16),
                lower ? "줄간격 감소" : "줄간격 증가", "",
                new BMessage(lower ? 'lsdn' : 'lsup'),
                B_FOLLOW_RIGHT | B_FOLLOW_TOP, B_WILL_DRAW),
        down(lower) {
    SetViewColor(247, 249, 253);
    SetToolTip(lower ? "줄간격 −5%" : "줄간격 +5%");
  }
  void Draw(BRect) override {
    SetHighColor(Value() ? rgb_color{205, 224, 255, 255}
                         : rgb_color{235, 241, 250, 255});
    FillRoundRect(Bounds(), 2, 2);
    SetHighColor(181, 198, 221);
    StrokeRoundRect(Bounds(), 2, 2);
    SetHighColor(42, 78, 123);
    float x = Bounds().Width() / 2, y = Bounds().Height() / 2;
    float h = down ? -Ui(2) : Ui(2);
    FillTriangle(BPoint(x - Ui(4), y + h), BPoint(x + Ui(4), y + h), BPoint(x, y - h));
  }
};
class FormatBar : public BView {
  BTextControl *size, *spacing;
  BPopUpMenu *gaps;
  InkButton *inks[4];
  int32 ink[4] = {0, 0xffffff, 0, 0};
  int32 gap = 0;
  BMenuField *sizeList, *gapMenu;
  SpacingArrow *arrows[2];
  bool labels = true;
  float spacingLeft = 0;
  void Arrange() {
    const float width = Bounds().Width();
    // Keep native text fields at system font height even on narrow windows.
    // Collapse labels before reducing icon spacing.
    labels = width >= Ui(940);
    float s = std::min(UiScale(), width / (labels ? 982.f : 890.f));
    float start = labels ? Ui(46) : 7;
    float end = width - 7;
    const float h = Ui(29), top = Ui(5);
    auto place = [&](BView *v, float x, float w, float y, float height) {
      // A native text/menu field sizes its own inner view at attachment.
      if (dynamic_cast<BTextControl *>(v) || dynamic_cast<BMenuField *>(v)) {
        float fieldHeight = v->Bounds().Height() + 1;
        y += (height - fieldHeight) / 2;
        height = fieldHeight;
      }
      v->MoveTo(roundf(x), roundf(y));
      v->ResizeTo(roundf(w) - 1, roundf(height) - 1);
      if (auto input = dynamic_cast<BTextControl *>(v))
        input->SetDivider(0);
    };
    float menu = std::max(42.f * s, Ui(33));
    float number = std::max(61.f * s, Ui(44));
    float arrow = 28 * s;
    place(arrows[0], end - arrow, arrow, top, h / 2 - 1);
    place(arrows[1], end - arrow, arrow, top + h / 2 + 1, h / 2 - 1);
    end -= arrow + 4;
    place(gapMenu, end - menu, menu, top, h);
    end -= menu;
    place(spacing, end - number, number, top, h);
    spacingLeft = end - number;
    end = spacingLeft - (labels ? Ui(55) : 7);
    float fontWidth = std::min(Ui(185), end - start - number - menu - 395 * s);
    place(family, start, fontWidth, top, h);
    start += fontWidth + 6 * s;
    place(size, start, number, top, h);
    start += number;
    place(sizeList, start, menu, top, h);
    start += menu + 9 * s;
    for (int i = 0; i < 4; ++i) {
      float w = (i < 2 ? 54 : 38) * s;
      place(inks[i], start, w - 2, top, h);
      start += w;
    }
    start += 6 * s;
    float dx = std::min(Ui(54), (end - start) / 6);
    for (int i = 0; i < 6; ++i)
      place(buttons[i], start + i * dx, dx - 2, top, h);
    Invalidate();
  }
  BMenuField *family;
  BPopUpMenu *fonts, *sizes;
  AlignButton *buttons[6];
  string currentName;
  int32 currentSize = -1;
  static string Points(int n) {
    if (!n)
      return "";
    char text[24];
    snprintf(text, sizeof text,
             n % 100 == 0  ? "%.0f"
             : n % 10 == 0 ? "%.1f"
                           : "%.2f",
             n / 100.);
    return text;
  }

public:
  FormatBar(float right)
      : BView(BRect(0, Ui(42), right, Ui(81) - 1), "서식 도구",
              B_FOLLOW_LEFT_RIGHT | B_FOLLOW_TOP,
              B_WILL_DRAW | B_FRAME_EVENTS | B_FULL_UPDATE_ON_RESIZE) {
    SetViewColor(247, 249, 253);
    fonts = new BPopUpMenu("글꼴");
    fonts->SetLabelFromMarked(false);
    family = new BMenuField(BRect(46, 5, 219, 5 + Ui(21) + 4), "font", nullptr, fonts, true,
                            B_FOLLOW_LEFT | B_FOLLOW_TOP);
    family->SetDivider(0);
    AddChild(family);
    size = new BTextControl(BRect(230, 5, 300, 33), "points", nullptr, "10",
                            new BMessage('ptin'));
    size->SetDivider(0);
    size->SetAlignment(B_ALIGN_LEFT, B_ALIGN_RIGHT);
    size->SetToolTip("글자 크기 (1~4096 pt) · Enter로 적용");
    AddChild(size);
    sizes = new BPopUpMenu("pt");
    sizes->SetLabelFromMarked(false);
    for (int n : {6,  7,  8,  9,  10, 11, 12, 13, 14, 15, 16, 18,
                  20, 22, 24, 26, 28, 32, 36, 40, 48, 54, 60, 72}) {
      auto m = new BMessage('pset');
      m->AddInt32("value", n * 100);
      sizes->AddItem(new BMenuItem(std::to_string(n).c_str(), m));
    }
    sizeList = new BMenuField(BRect(301, 5, 350, 5 + Ui(21) + 4), "sizes", nullptr, sizes,
                               true, B_FOLLOW_LEFT | B_FOLLOW_TOP);
    sizeList->SetDivider(0);
    AddChild(sizeList);
    inks[0] = new InkButton(368, 18, "글자색");
    inks[1] = new InkButton(422, 19, "형광펜 · 화살표로 색 선택 · Esc로 종료");
    inks[2] = new InkButton(477, 20, "밑줄");
    inks[3] = new InkButton(515, 21, "취소선");
    for (auto item : inks)
      AddChild(item);
    auto mode = B_FOLLOW_RIGHT | B_FOLLOW_TOP;
    spacing = new BTextControl(BRect(right - 146, 5, right - 90, 33), "spacing",
                               nullptr, "160", new BMessage('lsin'), mode);
    spacing->SetDivider(0);
    spacing->SetAlignment(B_ALIGN_LEFT, B_ALIGN_RIGHT);
    spacing->SetToolTip("줄간격 (1~500%) · Enter로 적용");
    AddChild(spacing);
    gaps = new BPopUpMenu("%");
    gaps->SetLabelFromMarked(false);
    for (int n : {100, 130, 160, 180, 200, 300}) {
      auto m = new BMessage('lset');
      m->AddInt32("value", n);
      gaps->AddItem(new BMenuItem((std::to_string(n) + "%").c_str(), m));
    }
    gapMenu = new BMenuField(BRect(right - 89, 5, right - 45, 5 + Ui(21) + 4),
                                  "spacing list", nullptr, gaps, true, mode);
    gapMenu->SetDivider(0);
    AddChild(gapMenu);
    AddChild(arrows[0] = new SpacingArrow(right, false));
    AddChild(arrows[1] = new SpacingArrow(right, true));
    for (int n = 0; n < 6; n++) {
      buttons[n] = new AlignButton(537 + 76 * n, n);
      AddChild(buttons[n]);
    }
    Arrange();
  }
  void FrameResized(float, float) override { Arrange(); }
  int32 ToggleValue(int op) const { return ink[op - 18] != 1; }
  int32 SpacingStep(int delta) const {
    return std::clamp<int32>((gap > 0 ? gap : 160) + delta, 1, 500);
  }
  string GapText() const {
    return gap > 0 ? std::to_string(gap) : gap < 0 ? "" : "기타";
  }
  int32 ReadSpacing() {
    char *end;
    const char *t = spacing->Text();
    long v = strtol(t, &end, 10);
    if (*end == '%')
      ++end;
    if (*end || v < 1 || v > 500) {
      spacing->SetText(GapText().c_str());
      return 0;
    }
    return int32(v);
  }
  void Effects(const Action &a, const int32 *pending, int pen, int last) {
    int32 vals[] = {int32(a.para), int32(a.index), int32(a.cell), int32(a.a)};
    for (int i = 0; i < 4; i++) {
      ink[i] = pending[i] >= 0 ? pending[i] : vals[i];
      bool hi = i == 1;
      inks[i]->Update(hi && (pen >= 0 || ink[i] == 0xffffff)
                          ? (pen >= 0 ? pen : last)
                          : ink[i],
                      hi ? pen >= 0 : i >= 2 && ink[i] == 1);
    }
    int n = int32(a.b);
    if (!spacing->TextView()->IsFocus() || n != gap) {
      gap = n;
      string label = GapText();
      if (label != spacing->Text())
        spacing->SetText(label.c_str());
      for (int i = 0; i < gaps->CountItems(); i++) {
        auto item = gaps->ItemAt(i);
        item->SetMarked(label + "%" == item->Label());
      }
    }
  }
  vector<string> FontNames() const {
    vector<string> names;
    for (int i = 0; i < fonts->CountItems(); ++i)
      names.emplace_back(fonts->ItemAt(i)->Label());
    return names;
  }
  bool NeedFonts() const { return fonts->CountItems() == 0; }
  void AddFont(const string &name, int32 id) {
    auto m = new BMessage('font');
    m->AddInt32("value", id);
    auto item = new BMenuItem(name.c_str(), m);
    fonts->AddItem(item);
    item->SetTarget(Window());
  }
  void AllAttached() override {
    BView::AllAttached();
    Arrange();
  }
  void AttachedToWindow() override {
    BView::AttachedToWindow();
    sizes->SetTargetForItems(Window());
    size->SetTarget(Window());
    spacing->SetTarget(Window());
    gaps->SetTargetForItems(Window());
    Arrange();
  }
  void Draw(BRect) override {
    SetHighColor(205, 216, 231);
    StrokeLine(Bounds().LeftBottom(), Bounds().RightBottom());
    for (float x : {inks[0]->Frame().left, buttons[0]->Frame().left})
      StrokeLine(BPoint(x - 4, Ui(7)), BPoint(x - 4, Ui(31)));
    if (labels) {
      SetHighColor(52, 72, 96);
      SetFontSize(Ui(12));
      DrawString("글꼴", BPoint(Ui(12), Ui(24)));
      DrawString("줄간격", BPoint(spacingLeft - Ui(46), Ui(24)));
    }
  }
  int32 StepSize(int change) const {
    return std::clamp<int32>((currentSize > 0 ? currentSize : 1000) + change,
                             100, 409600);
  }
  int32 ReadSize() {
    char *end;
    const char *t = size->Text();
    double v = strtod(t, &end);
    if (t == end || *end || !std::isfinite(v) || v < 1 || v > 4096) {
      size->SetText(Points(currentSize).c_str());
      return 0;
    }
    return std::lround(v * 100);
  }
  void Sync(const Entry &e, int pendingFont, int pendingSize) {
    auto selected = pendingFont < 0 ? nullptr : fonts->ItemAt(pendingFont);
    string name = selected ? selected->Label() : e.label;
    if (name.empty())
      name = "—";
    if (name != currentName) {
      currentName = name;
      for (int i = 0; i < fonts->CountItems(); i++) {
        auto item = fonts->ItemAt(i);
        item->SetMarked(name == item->Label());
      }
      family->MenuItem()->SetLabel(name.c_str());
      family->Invalidate();
    }
    int n = pendingSize > 0 ? pendingSize : e.op.a;
    if (!size->TextView()->IsFocus() || currentSize != n) {
      string value = Points(n);
      if (value != size->Text())
        size->SetText(value.c_str());
      currentSize = n;
      for (int i = 0; i < sizes->CountItems(); i++) {
        auto item = sizes->ItemAt(i);
        item->SetMarked(value == item->Label());
      }
    }
    for (auto b : buttons)
      b->Current(e.op.b);
  }
};
