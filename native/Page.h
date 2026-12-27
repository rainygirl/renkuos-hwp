class Page : public BView {
  std::unique_ptr<BBitmap> bitmap, thumbnail;
  // Downsample thin table rules before app_server scales to the fit view.
  void Downsample() {
    thumbnail.reset();
    int w = (bitmap->Bounds().IntegerWidth() + 1) / 2;
    int h = (bitmap->Bounds().IntegerHeight() + 1) / 2;
    if (w < 1 || h < 1)
      return;
    auto small = std::make_unique<BBitmap>(BRect(0, 0, w - 1, h - 1), B_RGB32);
    if (small->InitCheck() != B_OK)
      return;
    for (int y = 0; y < h; y++) {
      auto src = (const uint8 *)bitmap->Bits() + 2 * y * bitmap->BytesPerRow();
      auto dest = (uint8 *)small->Bits() + y * small->BytesPerRow();
      int stride = bitmap->BytesPerRow();
      for (int x = 0; x < w; x++, src += 8, dest += 4)
        for (int c = 0; c < 4; c++)
          dest[c] = (src[c] + src[c + 4] + src[stride + c] +
                     src[stride + c + 4] + 2) /
                    4;
    }
    thumbnail = std::move(small);
  }
  vector<Entry> marks;
  bool reveal = false, selecting = false;
  // Bitmap density is independent of fit-to-window and print geometry.
  float density = 1.5f;
  // A narrow Retina window should still show the beginning of each line.
  float EditZoom() const {
    return 1.5f * std::clamp(Bounds().Width() / 1216.f, 1.f, UiScale());
  }
  float zoom = 1.5f;
  BPoint offset{0, 10000}, last;
  bool dragging = false;
  BRect printRect, drawn;
  BPoint press;
  float pixelRatio = 1;

#include "Ruler.h"
public:
  int objectId = 0;
  vector<uint32> selection, selectedCells;
  bool SelectedObject(uint32 id) const {
    return std::find(selectedCells.begin(), selectedCells.end(), id) != selectedCells.end() || std::find(selection.begin(), selection.end(), id) != selection.end();
  }
  FormulaInput *formula = nullptr;
  struct Block {
    int para = -1, ctrl = -1, top = 0, left = 0, bottom = 0, right = 0;
    bool Intersects(const Block &b) const {
      return para >= 0 && para == b.para && ctrl == b.ctrl && top <= b.bottom &&
             left <= b.right && bottom >= b.top && right >= b.left;
    }
    bool Include(const Block &b) {
      auto prev = *this;
      top = std::min(top, b.top);
      left = std::min(left, b.left);
      bottom = std::max(bottom, b.bottom);
      right = std::max(right, b.right);
      return top != prev.top || left != prev.left || bottom != prev.bottom ||
             right != prev.right;
    }
  };
  Block block;
  vector<int> spots;
  int drawingTool = 0;
  vector<BPoint> strokePoints;
  vector<int> modelIds;
  bool drawingLine = false;
  int Under(BPoint p) const {
    return CellAt(int((p.x - drawn.left) * pixelRatio),
                  int((p.y - drawn.top) * pixelRatio));
  }
  // Keep one logical grid per active table. marks contains only the
  // printable fragments on the current sheet and is replaced on each draw.
  vector<Block> grid;
  Block entire;
  void SetTable(const vector<Entry> &entries, Action table) {
    grid.assign(entries.size() + 3, Block{});
    modelIds.assign(grid.size(), -1);
    entire = {};
    for (size_t k = 0; k < entries.size(); ++k) {
      auto a = entries[k].op;
      if (a.para != table.para || a.index != table.index)
        continue;
      if (a.kind == 3)
        entire = {int(a.para), int(a.index), 1, 1, int(a.a), int(a.b)};
      if (a.kind != 4)
        continue;
      modelIds[k + 3] = a.cell;
      int rows = 1, cols = 1;
      if (sscanf(entries[k].label.c_str(), "%d %d", &rows, &cols) != 2)
        continue;
      grid[k + 3] = {int(a.para), int(a.index),        int(a.a),
                     int(a.b),    int(a.a) + rows - 1, int(a.b) + cols - 1};
    }
  }
  int CellId(int row, int col) const {
    for (size_t i = 3; i < grid.size(); i++) {
      auto &v = grid[i];
      if (v.para >= 0 && row >= v.top && row <= v.bottom && col >= v.left &&
          col <= v.right)
        return i;
    }
    return 0;
  }

  static Block Grid(const Entry &e) {
    Block b;
    if (e.op.kind != 62 ||
        sscanf(e.label.c_str(), "%d %d %d %d %d %d", &b.para, &b.ctrl, &b.top,
               &b.left, &b.bottom, &b.right) != 6)
      return {};
    return b;
  }
  Block CellRange(int id) const {
    if (size_t(id) < grid.size() && grid[id].para >= 0)
      return grid[id];
    for (auto &e : marks)
      if (e.op.kind == 62 && int(e.op.b) == id)
        return Grid(e);
    return {};
  }
  int CellAt(int32 x, int32 y) const {
    for (auto &e : marks) {
      const auto &a = e.op;
      if (a.kind == 62 && x >= int32(a.para) && y >= int32(a.index) &&
          x < int32(a.para + a.cell) && y < int32(a.index + a.a))
        return a.b;
    }
    return 0;
  }
  int Neighbor(int id, int key) const {
    auto b = CellRange(id);
    if (b.para < 0)
      return 0;
    int row = key == B_UP_ARROW     ? b.top - 1
              : key == B_DOWN_ARROW ? b.bottom + 1
                                    : b.top;
    int col = key == B_LEFT_ARROW    ? b.left - 1
              : key == B_RIGHT_ARROW ? b.right + 1
                                     : b.left;
    return CellId(row, col);
  }
  bool SelectBlock(int start, int end) {
    return SelectArea(CellRange(start), CellRange(end));
  }
  bool SelectArea(Block b, Block last) {
    if (b.para < 0 || b.para != last.para || b.ctrl != last.ctrl)
      return false;
    b.Include(last);
    // Expand until no merged cell crosses the boundary.
    bool grow;
    do {
      grow = false;
      for (const auto &v : grid) {
        if (b.Intersects(v))
          grow |= b.Include(v);
      }
    } while (grow);
    block = b;
    Invalidate();
    return true;
  }
  void DrawBlock() {
    if (block.para < 0)
      return;
    PushState();
    for (auto &e : marks)
      if (spots.empty()
              ? block.Intersects(Grid(e))
              : (e.op.kind == 62 && std::find(spots.begin(), spots.end(),
                                              int(e.op.b)) != spots.end())) {
        auto r = Box(e.op);
        SetDrawingMode(B_OP_ALPHA);
        SetBlendingMode(B_CONSTANT_ALPHA, B_ALPHA_OVERLAY);
        SetHighColor(40, 126, 230, 72);
        FillRect(r);
        SetDrawingMode(B_OP_COPY);
        SetHighColor(27, 100, 212);
        StrokeRect(r);
      }
    PopState();
  }
  struct Operand {
    int kind = 0, from = 0, to = 0, grouped = 0;
    BRect box;
  };
  Operand operand;
  int32 partStart = -1, partEnd = -1;
  // Match the smallest painted fraction at the pointer for nested fractions.
  Operand Part(int id, int32 x, int32 y, int from = -1,
               bool outer = false) const {
    Operand best, parent;
    for (const auto &e : marks) {
      const auto &a = e.op;
      if ((a.kind < 63 || a.kind > 74) || int(a.b) != id)
        continue;
      Operand v;
      v.kind = a.kind;
      v.box = Box(a);
      if (sscanf(e.label.c_str(), "%d %d %d", &v.from, &v.to, &v.grouped) != 3)
        continue;
      if (from >= 0) {
        if (v.from == from && v.kind == operand.kind)
          return v;
        continue;
      }
      if (x < int32(a.para) || x >= int32(a.para + a.cell) ||
          y < int32(a.index) || y >= int32(a.index + a.a))
        continue;
      auto area = [](const Operand &t) {
        return t.box.Height() * t.box.Width();
      };
      if (outer && operand.kind && operand.from >= v.from &&
          operand.to <= v.to && (operand.from > v.from || operand.to < v.to) &&
          (!parent.kind || v.to - v.from < parent.to - parent.from))
        parent = v;
      if (!best.kind || (outer ? area(v) > area(best) : area(v) <= area(best)))
        best = v;
    }
    return parent.kind ? parent : best;
  }
  Operand NextPart(Operand current) const {
    Operand first, next;
    for (const auto &e : marks) {
      auto a = e.op;
      if (int(a.b) != objectId || a.kind < 63 || a.kind > 74)
        continue;
      Operand v;
      v.kind = a.kind;
      v.box = Box(a);
      if (sscanf(e.label.c_str(), "%d %d %d", &v.from, &v.to, &v.grouped) != 3)
        continue;
      if ((current.kind == 63 && v.kind == 64 &&
           fabsf(current.box.bottom - v.box.top) < .1f) ||
          (current.kind == 64 && v.kind == 63 &&
           fabsf(current.box.top - v.box.bottom) < .1f)) {
        if (fabsf(v.box.left - current.box.left) < .1f &&
            fabsf(v.box.right - current.box.right) < .1f)
          return v;
      }
      if (!first.kind || v.from < first.from)
        first = v;
      if (v.from > current.from && (!next.kind || v.from < next.from))
        next = v;
    }
    return next.kind ? next : first;
  }
  void DrawOperand() {
    auto current = Part(objectId, 0, 0, operand.from);
    auto r = current.kind ? current.box : operand.box;
    if (!r.IsValid())
      return;
    PushState();
    SetDrawingMode(B_OP_ALPHA);
    SetBlendingMode(B_CONSTANT_ALPHA, B_ALPHA_OVERLAY);
    SetHighColor(38, 126, 235, partStart != partEnd ? 68 : 26);
    FillRect(r);
    SetDrawingMode(B_OP_COPY);
    SetHighColor(12, 100, 208);
    StrokeRect(r);
    if (partStart == partEnd && partStart >= 0) {
      float x = partStart == 0 ? r.left : r.right;
      if (partStart > 0 && partStart < formula->TextLength()) {
        float total = formula->StringWidth(formula->Text());
        if (total > 0)
          x = r.left + r.Width() *
                           formula->StringWidth(formula->Text(), partStart) /
                           total;
      }
      StrokeLine(BPoint(x, r.top + 2), BPoint(x, r.bottom - 2));
    }
    PopState();
  }
  int FirstObject() const {
    for (auto &e : marks)
      if (e.op.kind >= 60 && e.op.kind <= 62)
        return e.op.b;
    return 0;
  }

private:
  // 1 horizontal, 2 vertical, 3 proportional, 4 inline anchor move
  int grip = 0;
  Action picked;
  BRect ghost;
  BRect Box(Action a) const {
    float x = drawn.left + a.para / pixelRatio,
          y = drawn.top + a.index / pixelRatio;
    return BRect(x, y, x + a.cell / pixelRatio, y + a.a / pixelRatio);
  }
  void ObjectOverlay() {
    BRect focus;
    for (auto &e : marks) {
      auto a = e.op;
      if (a.kind < 60 || a.kind > 62 || (int(a.b) != objectId && !SelectedObject(a.b)))
        continue;
      focus = Box(a);
      SetHighColor(16, 107, 213);
      if (!operand.kind)
        StrokeRect(focus);
      if (a.kind == 60) {
        for (auto p : {focus.RightBottom(),
                       BPoint(focus.right, (focus.top + focus.bottom) / 2),
                       BPoint((focus.left + focus.right) / 2, focus.bottom)}) {
          BRect h(p.x - 4, p.y - 4, p.x + 4, p.y + 4);
          SetHighColor(255, 255, 255);
          FillRect(h);
          SetHighColor(16, 107, 213);
          StrokeRect(h);
        }
      }
    }
    if (grip) {
      SetHighColor(0, 105, 219);
      StrokeRect(ghost, B_MIXED_COLORS);
      if (grip == 4 && (selection.size() > 1 || !selectedCells.empty()))
        for (auto &e : marks)
          if (e.op.kind >= 60 && e.op.kind <= 62 && e.op.b != picked.b && SelectedObject(e.op.b)) {
            auto box = Box(e.op);
            box.OffsetBy(ghost.LeftTop() - Box(picked).LeftTop());
            StrokeRect(box, B_MIXED_COLORS);
          }
    }
    if (formula && operand.kind) {
      DrawOperand();
      return;
    }
    if (formula) {
      float x = focus.IsValid() ? focus.left : drawn.left + 50;
      float y = focus.IsValid() ? focus.bottom + 6 : drawn.top + 90;
      if (y + 34 > Bounds().bottom)
        y = focus.top - 36;
      x = roundf(std::clamp(x, 30.f, Bounds().right - 366));
      y = roundf(std::clamp(y, 30.f, Bounds().bottom - 34));
      if (formula->Frame().LeftTop() != BPoint(x, y))
        formula->MoveTo(x, y);
      SetHighColor(29, 109, 201);
      StrokeRect(BRect(x - 1, y - 1, x + 360, y + 29));
    }
  }
  bool BeginObject(BPoint p) {
    if (formula || !drawn.Contains(p) ||
        (showRuler && (p.x < rail || p.y < rail)))
      return false;
    for (auto &e : marks) {
      auto a = e.op;
      if (a.kind != 62 && ((a.kind != 60 && a.kind != 61) || !SelectedObject(a.b)))
        continue;
      auto r = Box(a);
      auto outer = r;
      outer.InsetBy(-6, -6);
      if (!outer.Contains(p))
        continue;
      // Keep the center of short rows clickable in fit-to-page mode.
      float tolerance =
          a.kind == 62 ? std::clamp(r.Height() * .2f, 1.f, 5.f) : 5.f;
      bool right = fabsf(p.x - r.right) <= tolerance,
           bottom = fabsf(p.y - r.bottom) <= tolerance;
      if (a.kind != 60 && SelectedObject(a.b)) {
        grip = 4;
      } else if (a.kind == 62) {
        if (objectId || (!right && !bottom))
          continue;
        grip = right ? 1 : 2;
      } else {
        grip = right && bottom ? 3
               : right         ? 1
               : bottom        ? 2
               : r.Contains(p) ? 4
                               : 0;
        if (!grip)
          continue;
      }
      press = p;
      picked = a;
      ghost = r;
      SetMouseEventMask(B_POINTER_EVENTS, B_LOCK_WINDOW_FOCUS);
      return true;
    }
    return false;
  }
  void ObjectDrag(BPoint p) {
    auto d = p - press;
    ghost = Box(picked);
    if (grip == 4)
      ghost.OffsetBy(d);
    if (grip == 1 || grip == 3) {
      float aspect = ghost.Height() / std::max(1.f, ghost.Width());
      float dx = d.x;
      if (grip == 3 && aspect > 0 && fabsf(d.y) > fabsf(dx))
        dx = d.y / aspect;
      ghost.right = std::max(ghost.left + 8, ghost.right + dx);
      if (grip == 3)
        ghost.bottom = ghost.top + ghost.Width() * aspect;
    }
    if (grip == 2)
      ghost.bottom = std::max(ghost.top + 8, ghost.bottom + d.y);
    Invalidate();
  }
  void EndObject(BPoint p) {
    ObjectDrag(p);
    auto initial = Box(picked);
    BMessage m(SetObject);
    m.AddInt32("id", picked.b);
    m.AddInt32("grip", grip);
    m.AddInt32("dx",
               lroundf((ghost.Width() - initial.Width()) * pixelRatio * .75f));
    m.AddInt32(
        "dy", lroundf((ghost.Height() - initial.Height()) * pixelRatio * .75f));
    m.AddInt32("x", lroundf((p.x - drawn.left) * pixelRatio));
    m.AddInt32("y", lroundf((p.y - drawn.top) * pixelRatio));
    if (drawn.Contains(p) &&
        (fabsf(p.x - press.x) > 2 || fabsf(p.y - press.y) > 2))
      Window()->PostMessage(&m);
    grip = 0;
  }

public:
private:
  class Scroll : public BScrollBar {
    Page *page;
    bool vertical, syncing = false;

  public:
    Scroll(Page *p, BRect r, bool v)
        : BScrollBar(r, v ? "문서 세로 이동" : "지면 가로 이동", nullptr, 0, 1,
                     v ? B_VERTICAL : B_HORIZONTAL),
          page(p), vertical(v) {
      SetResizingMode(v ? B_FOLLOW_RIGHT | B_FOLLOW_TOP_BOTTOM
                        : B_FOLLOW_LEFT_RIGHT | B_FOLLOW_BOTTOM);
    }
    void Configure(float span, float viewport, float value, float step) {
      syncing = true;
      float min, max;
      GetRange(&min, &max);
      if (fabsf(span - max) > .01f)
        SetRange(0, span);
      float ratio = viewport / (viewport + span);
      if (fabsf(Proportion() - ratio) > .0001f)
        SetProportion(ratio);
      SetSteps(step, std::max(step, viewport - 40));
      if (fabsf(Value() - value) > .5f)
        SetValue(value);
      syncing = false;
    }
    void ValueChanged(float v) override {
      if (!syncing && Window())
        page->Scrolled(vertical, v);
    }
    void MessageReceived(BMessage *m) override {
      if (m->what == B_MOUSE_WHEEL_CHANGED)
        page->MessageReceived(m);
      else
        BScrollBar::MessageReceived(m);
    }
  };
  Scroll *vertical = nullptr, *horizontal = nullptr;
  float travelX = 0, travelY = 0, stride = 0;
  int pendingPage = -1;
  float pendingPosition = 0;
  bool wide = false;
  void SyncBars(float dx, float dy, BRect viewport) {
    if (!vertical)
      return;
    bool need = dx > .5f;
    if (need != wide) {
      wide = need;
      float delta = (wide ? -1 : 1) * (B_H_SCROLL_BAR_HEIGHT + 1);
      ResizeBy(0, delta);
      vertical->ResizeBy(0, delta);
      if (wide)
        horizontal->Show();
      else
        horizontal->Hide();
    }
    travelX = dx;
    travelY = dy;
    horizontal->Configure(2 * dx, viewport.Width(), dx - offset.x, 40);
    // One wheel step separates the bottom of each sheet from the next top.
    // A fitted sheet occupies a full viewport on the document track.
    float step = dy > .5f ? 60.f : viewport.Height();
    stride = 2 * dy + step;
    int current = band ? 0 : index, count = band ? 1 : pages;
    if (pendingPage < 0)
      vertical->Configure((count - 1) * stride + 2 * dy, viewport.Height(),
                          current * stride + dy - offset.y, step);
  }
  void Scrolled(bool v, float value) {
    reveal = false;
    if (!v) {
      offset.x = travelX - value;
      Invalidate();
      return;
    }
    if (stride <= 0)
      return;
    int target =
        band ? index
             : std::clamp(
                   int(floorf((value + (stride - 2 * travelY) / 2) / stride)),
                   0, pages - 1);
    float local =
        std::clamp(value - (band ? 0 : target) * stride, 0.f, 2 * travelY);
    if (target == index && pendingPage < 0) {
      offset.y = travelY - local;
      Invalidate();
      return;
    }
    if (pendingPage < 0)
      Window()->PostMessage('scrp');
    pendingPage = target;
    pendingPosition = travelY > .5f ? local / (2 * travelY) : 0;
  }

public:
  bigtime_t dragTick = 0;
  // Use the same scroll track as wheel and thumb drags. Only extend into
  // real cells on this sheet, never into a margin or an unrelated table.
  int DragScroll() {
    if (!selecting || pendingPage >= 0 || !vertical || system_time() < dragTick)
      return 0;
    int dir = last.y > Bounds().bottom - 16          ? 1
              : last.y < (showRuler ? rail : 0) + 16 ? -1
                                                     : 0;
    if (!dir || fabsf(press.y - last.y) < 5)
      return 0;
    dragTick = system_time() + (IsFit() ? 520000 : 85000);
    int id = 0;
    float best = 100000;
    for (auto &e : marks) {
      if (e.op.kind != 62 || !entire.Intersects(Grid(e)))
        continue;
      auto box = Box(e.op);
      if (box.top > Bounds().bottom || box.bottom < (showRuler ? rail : 0) ||
          last.x < box.left || last.x > box.right)
        continue;
      float dist = fabsf(last.y - std::clamp(last.y, box.top, box.bottom));
      if (dist < best) {
        id = e.op.b;
        best = dist;
      }
    }
    vertical->SetValue(vertical->Value() + dir * (IsFit() ? stride : 72.f));
    return id;
  }
  void InstallBars() {
    BRect r = BView::Frame();
    vertical = new Scroll(
        this,
        BRect(r.right + 1, r.top, r.right + 1 + B_V_SCROLL_BAR_WIDTH, r.bottom),
        true);
    horizontal = new Scroll(
        this,
        BRect(r.left, r.bottom - B_H_SCROLL_BAR_HEIGHT, r.right, r.bottom),
        false);
    Parent()->AddChild(vertical);
    Parent()->AddChild(horizontal);
    horizontal->Hide();
  }
  int RequestedPage() const { return pendingPage; }
  void EndScroll() {
    if (pendingPage == index && bitmap) {
      float dy =
          zoom ? std::max(0.f, (bitmap->Bounds().Height() * zoom / density -
                                Bounds().Height() + (showRuler ? rail : 0)) /
                                       2 +
                                   12)
               : 0;
      offset.y = dy * (1 - 2 * pendingPosition);
      reveal = false;
    }
    pendingPage = -1;
    Invalidate();
  }
  BandCanvas *band = nullptr;
  int RasterPercent() const { return int(Ui(150)); }
  bool showRuler = true;
  int pages = 1, index = 0;
  Page(BRect r)
      : BView(r, "print page", B_FOLLOW_ALL,
              B_WILL_DRAW | B_FULL_UPDATE_ON_RESIZE) {
    SetViewColor(117, 131, 146);
  }
  void Clear() {
    bitmap.reset();
    Invalidate();
  }
  bool Render(const string &bytes, int number, int scale, string &error) {
    Job j(bytes, 0);
    j.op.kind = 1;
    j.op.a = std::max(number, 0);
    j.op.b = scale;
    if (!j.Execute()) {
      error = j.output;
      Clear();
      return false;
    }
    return Accept(j, number, scale, error);
  }
  // Large custom sheets can exceed the bitmap budget at Retina density.
  // Retry the preview at 150%, keeping print size and hit testing unchanged.
  bool Preview(Job &j) {
    bool bandPreview = j.op.kind == 34;
    if (bandPreview)
      j.op.cell = RasterPercent();
    else
      j.op.b |= uint32(RasterPercent()) << 16;
    if (j.Execute())
      return true;
    if (RasterPercent() == 150 || j.output != "지면 크기 한도 초과")
      return false;
    j.items.clear();
    if (bandPreview)
      j.op.cell = 150;
    else
      j.op.b = (j.op.b & 0xffff) | (150u << 16);
    return j.Execute();
  }
  bool Frame(Job &j, bool follow, string &error) {
    int number = j.sections - 1;
    if (number != index)
      offset = {10000, 10000};
    reveal = follow;
    marks = std::move(j.items);
    Invalidate();
    return j.output.empty() || Accept(j, number, j.op.b >> 16, error);
  }
  bool Accept(Job &j, int number, int scale, string &error) {
    const auto meta = j.styles.at(0);
    pages = meta.face;
    index = std::clamp(number, 0, pages - 1);
    auto image = std::make_unique<BBitmap>(
        BRect(0, 0, meta.offset - 1, meta.size - 1), B_RGB32);
    if (image->InitCheck() != B_OK ||
        size_t(image->BitsLength()) != j.output.size()) {
      error = "지면 메모리 부족";
      Clear();
      return false;
    }
    memcpy(image->Bits(), j.output.data(), j.output.size());
    bitmap = std::move(image);
    density = scale / 100.f;
    if (scale == RasterPercent() && !IsPrinting())
      Downsample();
    else
      thumbnail.reset();
    Invalidate();
    return true;
  }
  void Draw(BRect) override {
    if (!bitmap)
      return;
    BRect src = bitmap->Bounds();
    if (IsPrinting()) {
      DrawBitmap(bitmap.get(), src, printRect, B_FILTER_BITMAP_BILINEAR);
      return;
    }
    BRect b = Bounds();
    int inset = showRuler ? rail : 0;
    b.left = b.top = inset;
    if (zoom) zoom = EditZoom();
    float magnification = zoom ? zoom / density
                   : std::min((b.Width() - 24) / src.Width(),
                              (b.Height() - 24) / src.Height());
    float w = magnification * src.Width(), h = magnification * src.Height();
    // Inline band coordinates are expressed at the original 150% zoom.
    float z = magnification * density / 1.5f;
    float dx = std::max(0.f, (w - b.Width()) / 2 + 12),
          dy = std::max(0.f, (h - b.Height()) / 2 + 12);
    offset.x = std::clamp(offset.x, -dx, dx);
    offset.y = std::clamp(offset.y, -dy, dy);
    BRect dest(0, 0, w, h);
    dest.OffsetTo(inset + (b.Width() - w) / 2 + offset.x,
                  inset + (b.Height() - h) / 2 + offset.y);
    if (reveal) {
      reveal = false;
      for (auto &e : marks) {
        auto a = e.op;
        if (a.kind != 30 || int(a.b) != index)
          continue;
        float scale = z * 0.015f;
        float x = dest.left + a.para * scale, y = dest.top + a.index * scale;
        auto shift = [](float v, float max) {
          return std::clamp(v, 24.f, max - 36.f) - v;
        };
        offset.x = std::clamp(offset.x + shift(x - inset, b.Width()), -dx, dx);
        offset.y = std::clamp(offset.y + shift(y - inset, b.Height()), -dy, dy);
        dest.OffsetTo(inset + (b.Width() - w) / 2 + offset.x,
                      inset + (b.Height() - h) / 2 + offset.y);
      }
    }
    SyncBars(dx, dy, b);
    drawn = dest;
    pixelRatio = 100.f / (1.5f * z);
    auto display = thumbnail && magnification < 0.47f ? thumbnail.get() : bitmap.get();
    DrawBitmap(display, display->Bounds(), dest, B_FILTER_BITMAP_BILINEAR);
    if (band) {
      auto body = BodyArea();
      float hu = z / 50.f;
      band->Draw(dest, z, dest.top + (band->header ? body.cell : body.a) * hu,
                 dest.left + body.para * hu, dest.left + body.index * hu);
      if (showRuler)
        DrawRuler();
      return;
    }
    for (const auto &e : marks) {
      auto a = e.op;
      if (block.para >= 0 || objectId || formula || a.kind >= 40 ||
          int(a.b) != index)
        continue;
      float x = dest.left + a.para / pixelRatio,
            y = dest.top + a.index / pixelRatio;
      BRect r(x, y, x + a.cell / pixelRatio, y + a.a / pixelRatio);
      if (a.kind >= 33 && a.kind <= 38) {
        PushState();
        SetHighColor(198, 42, 51);
        SetPenSize(1.4f);
        float mid = (x + r.right) / 2, base = r.bottom;
        if (a.kind == 33 || a.kind == 37)
          StrokeLine(BPoint(x, (y + base) / 2), BPoint(r.right, (y + base) / 2));
        if (a.kind == 34 || a.kind == 35 || a.kind == 36) {
          float dir = a.kind == 34 ? -1.f : 1.f;
          StrokeLine(BPoint(mid - 4, base), BPoint(mid, base + 5 * dir));
          StrokeLine(BPoint(mid, base + 5 * dir), BPoint(mid + 4, base));
          if (a.kind == 36)
            StrokeLine(BPoint(mid - 5, base), BPoint(mid + 5, base));
        } else {
          StrokeLine(BPoint(x, base), BPoint(r.right, base));
          if (a.kind == 37)
            StrokeLine(BPoint(r.right, base), BPoint(r.right + 5, base - 5));
        }
        PopState();
      } else if (a.kind == 31) {
        SetDrawingMode(B_OP_ALPHA);
        SetBlendingMode(B_CONSTANT_ALPHA, B_ALPHA_OVERLAY);
        SetHighColor(40, 126, 230, 85);
        FillRect(r);
        SetDrawingMode(B_OP_COPY);
      } else {
        SetHighColor(12, 99, 211);
        if (a.kind == 32)
          StrokeRect(r);
        else if (a.cell > 0 && a.a <= 100)
          FillRect(BRect(x, y, r.right, y + 1));
        else
          FillRect(BRect(x, y, x + 1, std::max(y + 12, r.bottom)));
      }
    }
    PushState();
    SetDrawingMode(B_OP_OVER);
    SetFontSize(std::clamp(1500.f / pixelRatio, Ui(9), Ui(14)));
    float priorY = -100, priorX = 0;
    for (auto &e : marks) {
      auto a = e.op;
      if ((a.kind < 44 || a.kind > 46) || int(a.b) != index)
        continue;
      float x = dest.left + a.para / pixelRatio,
            y = dest.top + a.index / pixelRatio;
      if (a.kind == 46) {
        SetHighColor(44, 121, 206);
        float d = std::clamp(145.f / pixelRatio, 1.f, 2.5f);
        y += a.a / pixelRatio * .63f;
        StrokeLine(BPoint(x, y), BPoint(x + d, y + d));
        StrokeLine(BPoint(x + d, y + d), BPoint(x + 2 * d, y));
        continue;
      }
      if (a.kind == 44) {
        SetHighColor(197, 73, 15);
        if (fabsf(y - priorY) < 6)
          x = std::min(priorX, x);
        x -= StringWidth(e.label.c_str()) + 4;
        priorX = x;
        priorY = y;
        if (x < dest.left) {
          x = dest.left + 2;
          y -= 14;
        }
      } else {
        SetHighColor(42, 124, 208);
        x += 2;
      }
      DrawString(e.label.c_str(),
                 BPoint(x, y + std::clamp(a.a / pixelRatio * .82f, Ui(9), Ui(16))));
    }
    PopState();
    DrawBlock();
    ObjectOverlay();
    if (drawingLine) {
      PushState();
      SetHighColor(drawingTool == 112 ? rgb_color{204, 62, 49, 255}
                                      : rgb_color{20, 110, 226, 255});
      SetPenSize(2);
      if (drawingTool == 153) {
        for (size_t i=1;i<strokePoints.size();++i)
          StrokeLine(strokePoints[i-1],strokePoints[i]);
      } else if (drawingTool == 109)
        StrokeRect(BRect(std::min(press.x, last.x), std::min(press.y, last.y),
                         std::max(press.x, last.x), std::max(press.y, last.y)));
      else
        StrokeLine(press, last);
      PopState();
    }
    if (showRuler)
      DrawRuler();
  }

  Action BodyArea() const {
    for (auto &e : marks)
      if (e.op.kind == 40)
        return e.op;
    return {};
  }
  void FocusBand(bool head, BPoint *click) {
    reveal = false;
    if (!click)
      offset.y = head ? 10000 : -10000;
    Invalidate();
    Window()->UpdateIfNeeded();
    if (band && click) {
      band->Transform(drawn, 100.f / (1.5f * pixelRatio));
      band->Place(*click);
    }
  }
  void Reset() {
    grid.clear();
    block = {};
    entire = {};
    pendingPage = -1;
    zoom = EditZoom();
    offset = {10000, 10000};
    marks.clear();
  }
  bool IsFit() const { return zoom == 0; }
  void Toggle() {
    zoom = zoom ? 0 : EditZoom();
    offset = {10000, band && !band->header ? -10000.f : 10000.f};
    reveal = !band;
    Invalidate();
  }
  void MessageReceived(BMessage *m) override {
    if (m->what == B_MOUSE_WHEEL_CHANGED && vertical) {
      float x = 0, y = 0;
      m->FindFloat("be:wheel_delta_y", &y);
      m->FindFloat("be:wheel_delta_x", &x);
      if (wide && (modifiers() & B_SHIFT_KEY)) {
        x += y;
        y = 0;
      }
      if (wide && x)
        horizontal->SetValue(horizontal->Value() + x * 60);
      if (y) {
        float step = travelY > .5f ? 60.f : stride;
        vertical->SetValue(vertical->Value() + y * step);
      }
      return;
    }
    BView::MessageReceived(m);
  }
  void Point(BPoint p, int phase) {
    if ((showRuler && (p.x < rail || p.y < rail)) || !bitmap ||
        !drawn.Contains(p))
      return;
    BMessage m(SelectPoint);
    m.AddInt32("x", std::lround((p.x - drawn.left) * pixelRatio));
    m.AddInt32("y", std::lround((p.y - drawn.top) * pixelRatio));
    m.AddInt32("phase", phase);
    Window()->PostMessage(&m);
  }
  void MouseDown(BPoint p) override {
    int32 buttons = 1, clicks = 1;
    Window()->CurrentMessage()->FindInt32("buttons", &buttons);
    Window()->CurrentMessage()->FindInt32("clicks", &clicks);
    if (band) {
      auto body = BodyArea();
      float y = (p.y - drawn.top) * pixelRatio * .75f;
      if (band->Contains(p) ||
          (drawn.Contains(p) && (band->header ? y < body.cell : y > body.a)))
        band->MouseDown(p);
      else {
        Window()->PostMessage('band');
        Point(p, 0);
      }
      return;
    }
    if (clicks == 2 && !drawingTool && drawn.Contains(p)) {
      for (const auto &e : marks) {
        if (e.op.kind == 68 && Box(e.op).Contains(p)) {
          BMessage m('inni');
          m.AddRect("frame", Box(e.op));
          m.AddString("label", e.label.c_str());
          Window()->PostMessage(&m);
          return;
        }
      }
    }
    if (drawingTool &&
        ((drawingTool == 109 || drawingTool == 153) ? drawn.Contains(p) : Under(p) != 0)) {
      press = last = p;
      drawingLine = true;
      strokePoints = {p};
      SetMouseEventMask(B_POINTER_EVENTS, B_LOCK_WINDOW_FOCUS);
      return;
    }
    if (!formula && grid.empty() && (modifiers() & B_SHIFT_KEY)) {
      for (auto &e : marks) {
        auto a = e.op;
        if (a.kind < 60 || a.kind > 62 || !Box(a).Contains(p)) continue;
        BMessage m('mult');
        m.AddInt32("id", a.b);
        Window()->PostMessage(&m);
        return;
      }
    }
    if ((modifiers() & B_CONTROL_KEY) && Under(p)) {
      Point(p, 4);
      return;
    }
    if (bitmap && (buttons & B_PRIMARY_MOUSE_BUTTON) && BeginObject(p))
      return;
    if (!formula && !objectId && bitmap && BeginRuler(p))
      return;
    if (clicks == 2 && bitmap && drawn.Contains(p)) {
      Action body = BodyArea();
      float y = (p.y - drawn.top) * pixelRatio * .75f;
      if (body.a && (y < body.cell || y > body.a)) {
        BMessage m(y < body.cell ? 'head' : 'foot');
        m.AddPoint("point", p);
        Window()->PostMessage(&m);
        return;
      }
    }
    press = last = p;
    dragging = !(buttons & B_PRIMARY_MOUSE_BUTTON);
    selecting = !dragging;
    SetMouseEventMask(B_POINTER_EVENTS, B_LOCK_WINDOW_FOCUS);
    if (selecting)
      Point(p, clicks == 2 ? 2 : (modifiers() & B_SHIFT_KEY) ? 1 : 0);
  }
  void MouseMoved(BPoint p, uint32, const BMessage *) override {
    if (drawingLine) {
      if (drawingTool == 153 && drawn.Contains(p) && strokePoints.size()<4095 &&
          (fabsf(last.x-p.x)+fabsf(last.y-p.y)>=2))
        strokePoints.push_back(p);
      last = p;
      Invalidate();
      return;
    }
    if (band) {
      band->MouseMoved(p, 0, nullptr);
      return;
    }
    if (grip) {
      ObjectDrag(p);
      return;
    }
    if (active >= 0) {
      MoveRuler(p);
      return;
    }
    if (dragging) {
      offset += p - last;
      last = p;
      Invalidate();
    }
    if (selecting && (fabsf(p.x - last.x) > 4 || fabsf(p.y - last.y) > 4)) {
      last = p;
      Point(p, 3);
    }
  }
  void MouseUp(BPoint p) override {
    if (drawingLine) {
      drawingLine = false;
      if (drawingTool == 153) {
        drawingTool = 0;
        Invalidate();
        if (!drawn.Contains(p)) return;
        strokePoints.push_back(p);
        BRect box(press,press);
        for (const auto &q:strokePoints) box=box|BRect(q,q);
        if (box.Width()+box.Height()<5) return;
        BMessage msg('skch');
        msg.AddInt32("w",std::max(1L,std::lround(box.Width()*pixelRatio*.75f)));
        msg.AddInt32("h",std::max(1L,std::lround(box.Height()*pixelRatio*.75f)));
        msg.AddInt32("x",std::lround((box.left-drawn.left)*pixelRatio));
        msg.AddInt32("y",std::lround((box.top-drawn.top)*pixelRatio));
        string points="curve";
        for (const auto &q:strokePoints)
          points+=" "+std::to_string(std::lround((q.x-box.left)*pixelRatio*.75f))+","+
                       std::to_string(std::lround((q.y-box.top)*pixelRatio*.75f));
        msg.AddString("curve",points.c_str());
        Window()->PostMessage(&msg);
        return;
      }
      if (drawingTool == 109) {
        drawingTool = 0;
        Invalidate();
        BMessage m('skch');
        m.AddInt32("w", std::lround(fabsf(p.x - press.x) * pixelRatio * .75f));
        m.AddInt32("h", std::lround(fabsf(p.y - press.y) * pixelRatio * .75f));
        m.AddInt32("x", std::lround((std::min(p.x, press.x) - drawn.left) *
                                    pixelRatio));
        m.AddInt32("y", std::lround((std::min(p.y, press.y) - drawn.top) *
                                    pixelRatio));
        if (drawn.Contains(p))
          Window()->PostMessage(&m);
        return;
      }
      BMessage m('line');
      m.AddInt32("mode", drawingTool);
      m.AddInt32("first", Under(press));
      m.AddInt32("last", Under(p));
      bool along = fabsf(p.x - press.x) > fabsf(p.y - press.y);
      m.AddBool("along", along);
      if (drawingTool == 111 && Under(press) == Under(p)) {
        for (const auto &entry : marks) {
          if (entry.op.kind != 62 || int(entry.op.b) != Under(press))
            continue;
          BRect box = Box(entry.op);
          if (!box.Contains(press) || box.Width() < 1 || box.Height() < 1)
            continue;
          float ratio = along ? ((press.y + p.y) / 2 - box.top) / box.Height()
                              : ((press.x + p.x) / 2 - box.left) / box.Width();
          m.AddInt32("ratio", std::clamp(int(std::lround(1000 * ratio)), 1, 999));
          break;
        }
      }
      drawingTool = 0;
      Invalidate();
      if (Under(p) && (fabsf(p.x - press.x) > 4 || fabsf(p.y - press.y) > 4))
        Window()->PostMessage(&m);
      return;
    }
    if (band) {
      band->MouseUp(p);
      return;
    }
    if (grip) {
      EndObject(p);
      return;
    }
    if (active >= 0) {
      EndRuler(p);
      return;
    }
    if (selecting && (fabsf(p.x - press.x) > 3 || fabsf(p.y - press.y) > 3)) {
      Point(p, 3);
      Window()->PostMessage('drag');
    }
    selecting = dragging = false;
  }
  void PrintPages(const string &bytes) {
    BPrintJob job("RenkuHWP");
    if (job.ConfigPage() != B_OK || job.ConfigJob() != B_OK)
      return;
    int original = index;
    string error;
    if (!Render(bytes, 0, 100, error)) {
      Alert(error);
      return;
    }
    int first = std::max(1, int(job.FirstPage())),
        lastPage = std::min(pages, int(job.LastPage()));
    if (lastPage < first) {
      Render(bytes, original, RasterPercent(), error);
      Alert("인쇄할 쪽 범위를 확인하세요.");
      return;
    }
    job.BeginJob();
    bool ok = true;
    for (int n = first; n <= lastPage; n++) {
      if (!job.CanContinue() || !Render(bytes, n - 1, 300, error)) {
        ok = false;
        break;
      }
      BRect paper = job.PaperRect(), area = job.PrintableRect(),
            src = bitmap->Bounds();
      // The rHWP layer geometry is 96 dpi. Print coordinates are points.
      float w = (src.Width() + 1) * 72.f / 288,
            h = (src.Height() + 1) * 72.f / 288;
      float fit = std::min({1.f, paper.Width() / w, paper.Height() / h});
      printRect = BRect(0, 0, w * fit - 1, h * fit - 1);
      printRect.OffsetTo((paper.Width() - printRect.Width()) / 2 - area.left,
                         (paper.Height() - printRect.Height()) / 2 - area.top);
      job.DrawView(this, BRect(0, 0, area.Width(), area.Height()),
                   BPoint(0, 0));
      job.SpoolPage();
    }
    if (ok && job.CanContinue())
      job.CommitJob();
    else
      job.CancelJob();
    if (!error.empty())
      Alert(error);
    Render(bytes, original, RasterPercent(), error);
  }
};
