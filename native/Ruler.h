// Included inside Page. Document geometry uses 7200 HWPUNIT per inch.
// The ruler shares the page bitmap's translation and 96 dpi scale.
const int rail = int(Ui(26));
struct Pin {
  int kind;
  float x, y;
  uint32 old;
};
vector<Pin> pins;
int active = -1, tabType = 0;
float guide = 0, origin = 0, limit = 0, pageEdge[4] = {}, rawMargin[4] = {},
      paraLeft = 0, unit = 1;
bool mirrored = false, allowMargin = false, allowPara = false;
Pin held{};
float Snap(float value) const {
  const float mm = 7200.f / 25.4f;
  return (modifiers() & B_SHIFT_KEY) ? value : roundf(value / mm) * mm;
}
void Label(float x, float y, const char *s) {
  SetDrawingMode(B_OP_OVER);
  DrawString(s, BPoint(roundf(x - StringWidth(s) / 2), roundf(y)));
  SetDrawingMode(B_OP_COPY);
}
void TabSign(int type, float x, float y) {
  SetPenSize(Ui(2));
  if (type == 2)
    StrokeLine(BPoint(x - Ui(5), y), BPoint(x + Ui(5), y));
  else
    StrokeLine(BPoint(x, y), BPoint(x + Ui(type == 1 ? -6 : 6), y));
  StrokeLine(BPoint(x, y), BPoint(x, y - Ui(6)));
  if (type == 3)
    FillEllipse(BPoint(x + Ui(4), y - Ui(4)), Ui(1), Ui(1));
  SetPenSize(1);
}
void Axis(bool vertical, float start, float end, float zero, float stop) {
  auto box = [&](float a, float b) {
    return vertical ? BRect(0, a, rail - 1, b) : BRect(a, 0, b, rail - 1);
  };
  float last = vertical ? Bounds().bottom : Bounds().right;
  SetHighColor(220, 228, 238);
  FillRect(box(rail, last));
  SetHighColor(197, 208, 223);
  FillRect(box(start, end));
  SetHighColor(253, 254, 255);
  FillRect(box(zero, stop));
  SetFontSize(Ui(10));
  const float mm = unit * 7200 / 25.4f;
  const int step = mm >= 3 ? 1 : mm >= 1.25f ? 5 : 10;
  int every = mm >= 2.1f * UiScale() ? 10 : mm >= UiScale() ? 20 : 50;
  int first =
      int(ceilf((std::max(start, float(rail)) - zero) / (mm * step))) * step;
  for (int n = first; zero + n * mm <= std::min(last, end); n += step) {
    float p = roundf(zero + n * mm);
    int h = int(Ui(n % 10 == 0 ? 7 : n % 5 == 0 ? 5 : 3));
    bool in = p >= zero - 0.5f && p <= stop + 0.5f;
    SetHighColor(in ? rgb_color{96, 117, 142, 255}
                    : rgb_color{138, 154, 174, 255});
    if (vertical)
      StrokeLine(BPoint(float(rail - h), p), BPoint(rail - 1, p));
    else
      StrokeLine(BPoint(p, float(rail - h)), BPoint(p, rail - 1));
    if (n % every == 0 && in) {
      char num[16];
      snprintf(num, sizeof num, "%d", n / 10);
      SetHighColor(51, 72, 100);
      if (vertical)
        Label(Ui(10), p + Ui(4), num);
      else
        Label(p, Ui(16), num);
    }
  }
  SetHighColor(160, 176, 196);
  if (vertical)
    StrokeLine(BPoint(rail - 1, rail), BPoint(rail - 1, last));
  else
    StrokeLine(BPoint(rail, rail - 1), BPoint(last, rail - 1));
}
void DrawRuler() {
  PushState();
  unit = 100.f / (75 * pixelRatio);
  Action body{}, margin{}, ps{}, cellBox{}, caret{};
  for (auto &e : marks) {
    auto a = e.op;
    switch (a.kind) {
    case 40:
      body = a;
      break;
    case 41:
      margin = a;
      break;
    case 42:
      ps = a;
      break;
    case 32:
      cellBox = a;
      break;
    case 30:
      caret = a;
      break;
    }
  }
  pageEdge[0] = drawn.left + body.para * unit;
  pageEdge[1] = drawn.left + body.index * unit;
  pageEdge[2] = drawn.top + body.cell * unit;
  pageEdge[3] = drawn.top + body.a * unit;
  mirrored = margin.b;
  rawMargin[0] = mirrored ? margin.index : margin.para;
  rawMargin[1] = mirrored ? margin.para : margin.index;
  rawMargin[2] = margin.cell;
  rawMargin[3] = margin.a;
  Axis(false, drawn.left, drawn.right, pageEdge[0], pageEdge[1]);
  Axis(true, drawn.top, drawn.bottom, pageEdge[2], pageEdge[3]);
  allowMargin = body.b;
  allowPara = allowMargin && ps.kind && caret.kind && int(caret.b) == index &&
              (!ps.a || cellBox.kind);
  origin = pageEdge[0];
  limit = pageEdge[1];
  if (ps.a && cellBox.kind) {
    origin = drawn.left + cellBox.para / pixelRatio;
    limit = origin + cellBox.cell / pixelRatio;
  }
  paraLeft = origin + int32(ps.para) * unit;
  limit -= int32(ps.cell) * unit;
  pins.clear();
  if (allowMargin) {
    for (int k = 0; k < 4; k++)
      pins.push_back(
          {k, k < 2 ? pageEdge[k] : Ui(21), k < 2 ? Ui(21) : pageEdge[k], 0});
  }
  if (allowPara) {
    pins.push_back({4, paraLeft + int32(ps.index) * unit, Ui(5), 0});
    for (auto &e : marks)
      if (e.op.kind == 43 && e.op.index < 4 && e.op.para < 0xffffff)
        pins.push_back({5 + int(e.op.index), origin + e.op.para * unit, Ui(22),
                        e.op.para + 1});
  }
  for (auto p : pins) {
    float x = roundf(p.x), y = roundf(p.y);
    if ((p.kind == 2 || p.kind == 3) ? y <= rail : x <= rail)
      continue;
    SetHighColor(39, 98, 190);
    if (p.kind < 2)
      FillTriangle(BPoint(x - Ui(6), rail - 1), BPoint(x + Ui(6), rail - 1), BPoint(x, Ui(17)));
    else if (p.kind < 4)
      FillTriangle(BPoint(rail - 1, y - Ui(6)), BPoint(rail - 1, y + Ui(6)), BPoint(Ui(17), y));
    else if (p.kind == 4) {
      SetHighColor(221, 110, 27);
      FillTriangle(BPoint(x - Ui(6), 1), BPoint(x + Ui(6), 1), BPoint(x, Ui(9)));
    } else
      TabSign(p.kind - 5, x, y);
  }
  SetHighColor(232, 239, 250);
  FillRect(BRect(0, 0, rail - 1, rail - 1));
  SetHighColor(37, 85, 165);
  TabSign(tabType, Ui(tabType == 0 || tabType == 3 ? 10 : tabType == 1 ? 16 : 13), Ui(16));
  if (active >= 0) {
    bool vert = active == 2 || active == 3;
    SetHighColor(30, 112, 208);
    if (vert)
      StrokeLine(BPoint(rail, guide), BPoint(Bounds().right, guide),
                 B_MIXED_COLORS);
    else
      StrokeLine(BPoint(guide, rail), BPoint(guide, Bounds().bottom),
                 B_MIXED_COLORS);
    float value = ValueAt(guide) * 25.4f / 7200;
    char buf[72];
    if (active >= 5 && held.old && removeTab)
      snprintf(buf, sizeof buf, "탭 삭제");
    else
      snprintf(buf, sizeof buf, "%s  %.1f mm",
               active < 4    ? "여백"
               : active == 4 ? "첫 줄"
                             : "탭",
               value);
    SetFontSize(Ui(12));
    float x = vert ? Ui(34) : std::clamp(guide + Ui(9), Ui(34), Bounds().right - Ui(135));
    float y = vert ? std::clamp(guide + Ui(8), Ui(33), Bounds().bottom - Ui(29)) : Ui(34);
    FillRoundRect(BRect(x, y, x + Ui(124), y + Ui(24)), 4, 4);
    SetHighColor(255, 255, 255);
    Label(x + Ui(62), y + Ui(17), buf);
  }
  PopState();
}
bool removeTab = false;
float ValueAt(float pos) {
  if (active < 4)
    return rawMargin[active] +
           (pos - pageEdge[active]) / unit * (active % 2 ? -1 : 1);
  return (pos - (active == 4 ? paraLeft : origin)) / unit;
}
bool BeginRuler(BPoint p) {
  if (!showRuler || (p.x >= rail && p.y >= rail))
    return false;
  if (p.x < rail && p.y < rail) {
    tabType = (tabType + 1) % 4;
    Invalidate();
    return true;
  }
  if (!allowMargin)
    return true;
  active = -1;
  removeTab = false;
  for (auto pin : pins) {
    if (fabsf(p.x - pin.x) <= Ui(7) && fabsf(p.y - pin.y) <= Ui(7)) {
      held = pin;
      active = pin.kind;
      break;
    }
  }
  if (active < 0 && allowPara && p.y < rail && p.x > origin && p.x < limit) {
    active = 5 + tabType;
    held = {active, p.x, Ui(21), 0};
  }
  if (active >= 0) {
    press = p;
    SetMouseEventMask(B_POINTER_EVENTS, B_LOCK_WINDOW_FOCUS);
    MoveRuler(p);
  }
  return true;
}
void MoveRuler(BPoint p) {
  bool vert = active == 2 || active == 3;
  float pos = vert ? held.y + p.y - press.y : held.x + p.x - press.x;
  removeTab = p.y > rail + Ui(12) || p.y < -Ui(10);
  if (active < 4) {
    float maximum = rawMargin[active] +
                    (fabsf(pageEdge[active] - pageEdge[active ^ 1]) / unit) -
                    2835;
    float value = std::clamp(Snap(ValueAt(pos)), 0.f, std::max(0.f, maximum));
    guide = pageEdge[active] +
            (value - rawMargin[active]) * unit * (active % 2 ? -1 : 1);
  } else {
    float base = active == 4 ? paraLeft : origin;
    float min = active == 4 ? base - (limit - base) * .9f : origin;
    guide =
        std::clamp(base + Snap(ValueAt(pos)) * unit, std::max(min, drawn.left),
                   std::max(std::max(min, drawn.left), limit - 3));
  }
  Invalidate();
}
void EndRuler(BPoint p) {
  MoveRuler(p);
  bool moved = fabsf(p.x - press.x) > 2 || fabsf(p.y - press.y) > 2;
  if ((moved || (active >= 5 && !held.old)) &&
      !(active >= 5 && !held.old && removeTab)) {
    int kind = active;
    if (mirrored && kind < 2)
      kind ^= 1;
    if (kind >= 5 && removeTab)
      kind = 9;
    BMessage m('rset');
    m.AddInt32("op", kind | (held.old << 8));
    m.AddInt32("value", std::lround(ValueAt(guide)));
    Window()->PostMessage(&m);
  }
  active = -1;
  Invalidate();
}
