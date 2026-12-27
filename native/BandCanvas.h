#pragma once
// Keep IME and undo in an offscreen text view. One atomic scalar per inline
// object means arrows, deletion and drag selection cannot split its value.
class BandText : public BTextView {
  vector<string> objects;

public:
  using BTextView::BTextView;
  void KeyDown(const char *bytes, int32 n) override {
    if (n == 1 && bytes[0] == B_ESCAPE) {
      Window()->PostMessage('band');
      return;
    }
    BTextView::KeyDown(bytes, n);
  }
  string Encode(const string &value) {
    string out;
    for (size_t i = 0; i < value.size();) {
      size_t first = value.find("⟦", i);
      if (first == string::npos) {
        out += value.substr(i);
        break;
      }
      size_t end = value.find("⟧", first);
      if (end == string::npos) {
        out += value.substr(i);
        break;
      }
      out += value.substr(i, first - i);
      end += strlen("⟧");
      auto token = value.substr(first, end - first);
      auto it = std::find(objects.begin(), objects.end(), token);
      unsigned n = it - objects.begin();
      if (it == objects.end())
        objects.push_back(token);
      unsigned u = 0xe000 + n;
      out += char(0xe0 | (u >> 12));
      out += char(0x80 | ((u >> 6) & 63));
      out += char(0x80 | (u & 63));
      i = end;
    }
    return out;
  }
  string Decode(const string &text) const {
    string out;
    for (size_t i = 0; i < text.size();) {
      auto p = reinterpret_cast<const unsigned char *>(text.data() + i);
      if (i + 2 < text.size() && (p[0] == 0xee || p[0] == 0xef)) {
        unsigned n =
            ((p[0] & 15) << 12 | (p[1] & 63) << 6 | (p[2] & 63)) - 0xe000;
        if (n < objects.size()) {
          out += objects[n];
          i += 3;
          continue;
        }
      }
      out += text[i++];
    }
    return out;
  }
  void Reset(const string &text) {
    objects.clear();
    SetText(Encode(text).c_str());
  }
  string Value() const { return Decode(Text()); }
};
class BandCanvas {
  BView *surface;
  BandText *input;

  vector<Entry> zones;
  float dx = 0, dy = 0, scale = 1;
  int32 anchor = 0, prevA = -1, prevB = -1;
  bool dragging = false, resizing = false;
  BRect ghost;
  string shown;
  bigtime_t due = 0;
  BRect Rect(const Action &z) const {
    float x = dx + scale * z.para, y = dy + scale * z.index;
    return BRect(x, y, x + scale * z.cell, y + scale * z.a);
  }
  int32 End(size_t i) const {
    return i + 1 < zones.size() ? zones[i + 1].op.b : input->TextLength();
  }
  int32 Hit(BPoint p, bool pick) {
    int32 best = input->TextLength();
    float distance = 1e20f;
    for (size_t i = 0; i < zones.size(); ++i) {
      auto z = zones[i].op;
      BRect r = Rect(z);
      if (pick && (z.kind == 1 || z.kind == 2) && r.Contains(p)) {
        input->Select(z.b, End(i));
        surface->Invalidate();
        return -1;
      }
      float vy = std::max(0.f, std::max(r.top - p.y, p.y - r.bottom));
      float d = fabsf(p.x - r.left) + vy * 50;
      if (d < distance) {
        best = z.b;
        distance = d;
      }
      if (z.kind != 3 && p.x > r.left) {
        d = fabsf(p.x - r.right) + vy * 50;
        if (d < distance) {
          best = End(i);
          distance = d;
        }
      }
    }
    return best;
  }

public:
  bool header;
  BandCanvas(BView *v, BandText *t, bool head)
      : surface(v), input(t), header(head) {}
  void Present(Job &j) {
    shown = input->Text();
    due = 0;
    prevA = -1;
    zones = std::move(j.items);
    surface->Invalidate();
  }
  bool Contains(BPoint p) const {
    for (auto &e : zones)
      if (Rect(e.op).InsetByCopy(-6, -6).Contains(p))
        return true;
    return false;
  }
  void Pulse() {
    if (shown != input->Text()) {
      if (!due)
        due = system_time() + 45000;
      if (system_time() >= due) {
        due = system_time() + 500000;
        surface->Window()->PostMessage('live');
      }
    }
    int32 a, b;
    input->GetSelection(&a, &b);
    if (a != prevA || b != prevB) {
      prevA = a;
      prevB = b;
      surface->Window()->PostMessage('sync');
      surface->Invalidate();
    }
  }
  void Transform(BRect dest, float z) {
    dx = dest.left;
    dy = dest.top;
    scale = z;
  }
  void Place(BPoint p) {
    int32 pos = Hit(p, true);
    if (pos >= 0)
      input->Select(pos, pos);
  }
  void Draw(BRect dest, float z, float edge, float left, float right) {
    Transform(dest, z);
    int32 a, b;
    input->GetSelection(&a, &b);
    surface->PushState();
    surface->SetHighColor(63, 133, 210);
    surface->StrokeLine(BPoint(left, edge), BPoint(right, edge),
                        B_MIXED_COLORS);
    for (size_t i = 0; i < zones.size(); ++i) {
      auto z = zones[i].op;
      auto r = Rect(z);
      bool selected = int32(z.b) >= a && int32(z.b) < b;
      if (z.kind == 1) {
        surface->SetHighColor(50, 131, 217);
        surface->StrokeLine(BPoint(r.left, r.bottom + 2),
                            BPoint(r.right, r.bottom + 2));
      }
      if (selected) {
        surface->SetDrawingMode(B_OP_ALPHA);
        surface->SetHighColor(36, 122, 235, 64);
        surface->FillRect(r);
        surface->SetDrawingMode(B_OP_COPY);
        if (z.kind == 1 || z.kind == 2) {
          surface->SetHighColor(22, 102, 216);
          surface->StrokeRect(r);
          if (z.kind == 2) {
            auto end = r.RightBottom();
            surface->FillRect(
                BRect(end.x - 4, end.y - 4, end.x + 4, end.y + 4));
          }
        }
      }
      if (a == b && int32(z.b) == a) {
        surface->SetHighColor(24, 86, 183);
        surface->SetPenSize(2);
        surface->StrokeLine(r.LeftTop(), r.LeftBottom());
        surface->SetPenSize(1);
      }
    }
    if (resizing) {
      surface->SetHighColor(25, 111, 231);
      surface->StrokeRect(ghost);
    }
    surface->PopState();
  }
  void MouseDown(BPoint p) {
    input->MakeFocus();
    int32 a, b;
    input->GetSelection(&a, &b);
    for (size_t i = 0; i < zones.size(); i++) {
      auto z = zones[i].op;
      if (z.kind != 2 || int32(z.b) != a || End(i) != b)
        continue;
      auto r = Rect(z);
      auto end = r.RightBottom();
      if (fabsf(end.x - p.x) < 7 && fabsf(end.y - p.y) < 7) {
        ghost = r;
        resizing = true;
        surface->SetMouseEventMask(B_POINTER_EVENTS, B_LOCK_WINDOW_FOCUS);
        return;
      }
    }
    anchor = Hit(p, true);
    if (anchor < 0)
      return;
    dragging = true;
    input->Select(anchor, anchor);
    surface->SetMouseEventMask(B_POINTER_EVENTS, B_LOCK_WINDOW_FOCUS);
    surface->Invalidate();
  }
  void MouseMoved(BPoint p, uint32, const BMessage *) {
    if (resizing) {
      ghost.right = std::max(ghost.left + 6, p.x);
      ghost.bottom = std::max(ghost.top + 6, p.y);
      surface->Invalidate();
      return;
    }
    if (!dragging)
      return;
    int32 to = Hit(p, false);
    input->Select(std::min(anchor, to), std::max(anchor, to));
    surface->Invalidate();
  }
  void MouseUp(BPoint) {
    dragging = false;
    if (resizing) {
      resizing = false;
      BMessage m('bsdr');
      float mm = 25.4f / (144 * scale);
      m.AddFloat("w", ghost.Width() * mm);
      m.AddFloat("h", ghost.Height() * mm);
      surface->Window()->PostMessage(&m);
      surface->Invalidate();
    }
  }
};
