#pragma once
#include "CharacterProfile.h"
#include <InterfaceDefs.h>
#include <CheckBox.h>
#include <ScrollBar.h>
#include <Messenger.h>
extern "C" int32 renku_preview(const char*,size_t,const char*,size_t,int32,uint8*,size_t);
extern "C" uint64 renku_jamo(uint32);

extern "C" uint32 renku_character(uint32, uint32);

// The picker posts a single insertion to the original editor. It never
// modifies the clipboard or retains a pointer to the document.
class CharacterPicker : public BWindow {
  static float PickerScale() { return PanelScale(758, 654); }
  static BRect PickerRect(float l, float t, float r, float b) {
    return ScaledRect(PickerScale(), l, t, r, b);
  }
  static constexpr int columns = 16, rows = 11, cellSize = 29,
                       capacity = columns * rows;
  BMessenger receiver;
  int32 destination;
  vector<string> categories;
  vector<vector<uint32>> groups;
  BListView *list;
  BTextControl *code, *input;
  BStringView *status;
  BButton *star, *editArea, *resetArea, *moveLeft, *moveRight, *removeChar;
  int group = 0, selected = 0;
  string settings;
  vector<string> faces;
  int32 faceIndex = -1;
  bool PaintHFT(BView *view,const string &text,BRect box,int32 pixels) const {
    if (faceIndex < 0 || faceIndex >= int32(faces.size())) return false;
    const auto &family=faces[faceIndex];
    uint8 alpha[56*56];
    int n=renku_preview(family.data(),family.size(),text.data(),text.size(),pixels,alpha,sizeof(alpha));
    if (n<=0 || n>56) return false;
    BBitmap image(BRect(0,0,n-1,n-1),B_RGBA32);
    if (image.InitCheck()!=B_OK) return false;
    auto color=view->HighColor();
    for (int y=0;y<n;++y) {
      auto row=static_cast<uint8*>(image.Bits())+image.BytesPerRow()*y;
      for (int x=0;x<n;++x) {
        row[4*x]=color.blue;
        row[4*x+1]=color.green;
        row[4*x+2]=color.red;
        row[4*x+3]=alpha[y*n+x];
      }
    }
    view->PushState();
    view->SetDrawingMode(B_OP_ALPHA);
    view->SetBlendingMode(B_PIXEL_ALPHA,B_ALPHA_OVERLAY);
    view->DrawBitmap(&image,BPoint(floorf((box.left+box.right+1-n)/2),
                                   floorf((box.top+box.bottom+1-n)/2)));
    view->PopState();
    return true;
  }
  bool ApplyFace(BFont &font) const {
    if (faceIndex < 0 || faceIndex >= int32(faces.size())) return false;
    auto &name = faces[faceIndex];
    if (font.SetFamilyAndStyle(name.c_str(), nullptr) == B_OK) return true;
    if (name == "함초롬바탕") return font.SetFamilyAndStyle("HCR Batang",nullptr) == B_OK;
    if (name == "함초롬돋움") return font.SetFamilyAndStyle("HCR Dotum",nullptr) == B_OK;
    return false;
  }

  // Sequence IDs stay inside this window. Files, messages and settings
  // always receive the actual Unicode scalars.
  std::map<string, uint32> clusters;
  std::map<uint64, uint32> previews;
  CharacterProfile profile;
  string Utf8(uint32 n) const {
    if ((n >> 16) == 0x13) {
      auto it = profile.codes.find(n & 65535);
      return it == profile.codes.end() ? string() : it->second;
    }
    if (n >= 0x110000) {
      string s;
      for (uint64 v = renku_jamo(n); v; v >>= 16)
        s += Utf8(v & 65535);
      return s;
    }
    if (n < 32 || (n >= 127 && n < 160) || (n & 0xffff) > 0xfffd ||
        n > 0x10ffff || (n >= 0xd800 && n <= 0xdfff))
      return {};
    if (n < 128)
      return string(1, char(n));
    string tail;
    int count = n < 2048 ? 1 : n < 65536 ? 2 : 3;
    for (int i = 0; i < count; ++i) {
      tail.insert(tail.begin(), char(128 | (n & 63)));
      n >>= 6;
    }
    return char((count == 1 ? 192 : count == 2 ? 224 : 240) | n) + tail;
  }
  string Glyph(uint32 n) const {
    if ((n >> 16) == 0x13) {
      auto it = clusters.find(Utf8(n));
      if (it != clusters.end() && (it->second >> 16) != 0x13)
        return Glyph(it->second);
      return Utf8(n);
    }
    if (n >= 0x110000) {
      auto it = previews.find(renku_jamo(n));
      if (it != previews.end())
        return Utf8(it->second);
    }
    return Utf8(n);
  }
  vector<uint32> Codes(const string &text) const {
    vector<uint32> values;
    for (size_t i = 0; i < text.size();) {
      // Every leading, medial and trailing jamo here takes three UTF-8 bytes.
      if ((unsigned char)text[i] == 0xe1 || (unsigned char)text[i] == 0xea) {
        bool matched = false;
        for (size_t bytes : {9, 6}) {
          if (i + bytes > text.size())
            continue;
          auto it = clusters.find(text.substr(i, bytes));
          if (it != clusters.end()) {
            values.push_back(it->second);
            i += bytes;
            matched = true;
            break;
          }
        }
        if (matched)
          continue;
      }
      unsigned char c = text[i++];
      int left = c < 128 ? 0 : c < 224 ? 1 : c < 240 ? 2 : 3;
      uint32 n = left ? c & (127 >> (left + 1)) : c;
      while (left-- && i < text.size())
        n = (n << 6) | (text[i++] & 63);
      if (!Utf8(n).empty())
        values.push_back(n);
    }
    return values;
  }
  static void Remember(vector<uint32> &v, uint32 n, size_t limit) {
    v.erase(std::remove(v.begin(), v.end(), n), v.end());
    v.insert(v.begin(), n);
    if (v.size() > limit)
      v.resize(limit);
  }
  std::map<int, vector<uint32>> originals;
  bool Editable() const {
    return table == 0 && group >= primary[0] && group < begin[1];
  }
  void SaveLayout() {
    if (settings.empty()) return;
    std::ofstream out(settings + "-layout");
    out << table << ' ' << magnify->Value() << ' ' << extras->Value() << '\n';
    for (int i = 0; i < 4; ++i)
      out << lastGroup[i] - begin[i] << ' ' << lastIndex[i] << '\n';
    for (const auto &entry : originals) {
      out << entry.first - primary[0];
      for (auto n : groups[entry.first]) out << ' ' << n;
      out << '\n';
    }
  }
  int LoadLayout() {
    if (settings.empty()) return 0;
    std::ifstream in(settings + "-layout");
    int tab, zoom, more;
    if (!(in >> tab >> zoom >> more) || tab < 0 || tab > 3) return 0;
    magnify->SetValue(zoom == 1);
    extras->SetValue(more == 1);
    for (int i = 0; i < 4; ++i) {
      int offset, pos;
      if (!(in >> offset >> pos)) return 0;
      if (offset >= 0 && offset < begin[i+1]-begin[i]) {
        lastGroup[i] = begin[i]+offset;
        lastIndex[i] = pos;
      }
    }
    string line;
    while (std::getline(in,line)) {
      std::istringstream row(line);
      int index;
      if (!(row >> index) || index < 0 || index >= limit[0]-primary[0]) continue;
      vector<uint32> data;
      uint32 n;
      while (row >> n && data.size() < 65536 && n <= 0x13ffff && !Utf8(n).empty())
        data.push_back(n);
      if (!row.eof()) continue;
      int g = primary[0] + index;
      originals.emplace(g,groups[g]);
      groups[g] = std::move(data);
    }
    return tab;
  }
  void Save() {
    SaveLayout();
    if (settings.empty())
      return;
    std::ofstream out(settings);
    for (int g : {1, 2}) {
      for (auto n : groups[g])
        out << Utf8(n);
      out << "\n";
    }
    for (int g = customStart; g < begin[1]; ++g) {
      out << categories[g] << "\t";
      for (auto n : groups[g])
        out << Utf8(n);
      out << "\n";
    }
  }
  void Group(const char *label, const char *chars) {
    categories.push_back(label);
    groups.push_back(Codes(chars));
  }
  void Range(const char *label, uint32 first, uint32 last) {
    Group(label, "");
    for (uint32 n = first; n <= last; n++)
      if (!Utf8(n).empty())
        groups.back().push_back(n);
  }
  int customStart = 0, compatIndex = 0;
  BTextControl *areaName;
  int table = 0, begin[5] = {}, lastGroup[4] = {}, lastIndex[4] = {};
  BButton *tabs[4];
  BTextControl *search;
  vector<vector<uint32>> source;
  vector<int> shown;

  void Block(const char *name, uint32 first, uint32 last) {
    for (int i = primary[1]; i < limit[1]; ++i)
      if (categories[i] == name && !groups[i].empty() &&
          groups[i].front() == first && groups[i].back() == last) return;
    Range(name, first, last);
  }
  void Compatibility() {
    Group("한글 호환 영역", "");
    const auto all = groups.size() - 1;
    Range("한글 호환 · 키캡", 0xf035f, 0xf03c4);
    Range("한글 호환 · 원 문자 조각", 0xf0288, 0xf02e9);
    Range("한글 호환 · 원 문자 조각 2", 0xf0490, 0xf04f3);
    Range("한글 호환 · 네모 문자", 0xf009c, 0xf00ed);
    Range("한글 호환 · 원 문자", 0xf00ee, 0xf01b1);
    Range("한글 호환 · 사각 문자", 0xf01b2, 0xf0287);
    Range("한글 호환 · 수학·음악 기호", 0xf0000, 0xf005f);
    Range("한글 호환 · 도형과 기호", 0xf0060, 0xf009b);
    Range("한글 호환 · 선과 무늬", 0xf02ea, 0xf035e);
    Range("한글 호환 · 그림 기호", 0xf03c5, 0xf03ee);
    Range("한글 호환 · 한글과컴퓨터", 0xf03ef, 0xf03f4);
    Range("한글 호환 · 라틴 문자", 0xf0400, 0xf0411);
    Range("한글 호환 · 확장 문자 1", 0xf0420, 0xf0429);
    Range("한글 호환 · 확장 문자 2", 0xf0440, 0xf0445);
    Range("한글 호환 · 가나", 0xf0450, 0xf0470);
    Range("한글 호환 · 히브리 문자", 0xf0500, 0xf06d4);
    Range("한글 호환 · 한자", 0xf0700, 0xf070c);
    Range("한글 호환 · 괘선", 0xf0800, 0xf0849);
    Range("한글 호환 · 문장 부호", 0xf0850, 0xf0855);
    for (auto i = all + 1; i < groups.size(); ++i)
      groups[all].insert(groups[all].end(), groups[i].begin(), groups[i].end());
    std::sort(groups[all].begin(), groups[all].end());
  }
  // Keep holes at their desktop coordinates. Utf8 rejects control codes
  // and invalid scalars when the user actually tries to insert one.
  void Slots(const char *name, uint32 a, uint32 b) {
    Group(name, "");
    for (uint32 i = a; i <= b; ++i)
      groups.back().push_back(i);
  }
  void Legacy(int t, const char *name, int a, int b) {
    vector<uint32> values, codes;
    for (int i = a; i <= b; i++) {
      // KS rows are 94 positions wide, including unassigned slots.
      if (t == 3 && i >= 128 && ((i & 255) < 0xa1 || (i & 255) > 0xfe))
        continue;
      uint32 n;
      if (t == 2 && i >= 128) {
        auto it = profile.codes.find(i);
        if (it == profile.codes.end()) {
          if (i < 0x8000) {
            codes.push_back(i);
            values.push_back(0);
          }
          continue;
        }
        n = 0x130000u + i;
        if (i >= 0x8000 && it->second.size() >= 6)
          clusters.emplace(it->second, n);
      } else {
        n = renku_character(t, i);
      }
      if (n || t == 3 || (t == 2 && i < 0x8000)) {
        values.push_back(n);
        codes.push_back(i);
      }
    }

    categories.push_back(name);
    groups.push_back(std::move(values));
    source.push_back(std::move(codes));
  }
  void AdditionalHnc() {
    vector<uint32> values, codes;
    std::set<uint32> placed;
    for (int i = primary[2]; i < limit[2]; ++i)
      placed.insert(source[i].begin(),source[i].end());
    for (const auto &entry : profile.codes) {
      if (entry.first >= 0x8000 || placed.count(entry.first)) continue;
      values.push_back(0x130000u + entry.first);
      codes.push_back(entry.first);
    }
    if (values.empty()) return;
    categories.push_back("그 밖의 HNC 코드");
    groups.push_back(std::move(values));
    source.push_back(std::move(codes));
  }
  void OldHangul() {
    Group("옛한글 · 첫가끝", "");
    for (uint32 n = 0xe0bc; n <= 0xf8f7; n++) {
      auto id = 0x110000 + n;
      auto j = renku_jamo(id);
      if (!j)
        continue;
      groups.back().push_back(id);
      if (j > 65535) {
        clusters.emplace(Utf8(id), id);
        if (n <= 0xf66e)
          previews.emplace(j, n);
      }
    }
    Group("옛한글 · 아래아", "");
    for (auto id : groups[groups.size() - 2]) {
      auto v = (renku_jamo(id) >> 16) & 65535;
      if (v == 0x119e || v == 0x11a1)
        groups.back().push_back(id);
    }
    Group("옛한글 · 자주 쓰는 자모", "ᆞᆡᅀᅌᅙᄫᇫᇰᇹ〮〯");
    Range("옛한글 · 초성", 0x1100, 0x115f);
    Range("옛한글 · 중성", 0x1160, 0x11a7);
    Range("옛한글 · 종성", 0x11a8, 0x11ff);
    Range("옛한글 · 초성 확장", 0xa960, 0xa97c);
    Range("옛한글 · 중성 확장", 0xd7b0, 0xd7c6);
    Range("옛한글 · 종성 확장", 0xd7cb, 0xd7fb);
  }
  int primary[4] = {}, limit[4] = {};
  bool Expanded(int g) const {
    return (g < primary[table] || g >= limit[table]) &&
           !(table == 0 && g >= customStart);
  }
  void User(const char *name, std::initializer_list<uint32> values) {
    categories.push_back(name);
    groups.emplace_back(values);
  }
  void Catalogs() {
    profile.Load();
    OldHangul();
#include "Hanword2022Areas.inc"
    begin[4] = categories.size();
    for (int i = 1; i < 4; ++i)
      lastGroup[i] = begin[i];
  }
  int UserArea(const string &name) {
    if (name.empty() || name.size() > 96 ||
        name.find_first_of("\t\n\r") != string::npos)
      return -1;
    for (int i = 0; i < begin[1]; i++)
      if (categories[i] == name)
        return i >= customStart ? i : -1;
    int g = begin[1];
    ++compatIndex;
    for (int t = 1; t < 4; ++t) {
      ++primary[t];
      ++limit[t];
    }
    categories.insert(categories.begin() + g, name);
    groups.emplace(groups.begin() + g);
    source.emplace(source.begin() + g);
    for (int i = 1; i < 5; i++)
      ++begin[i];
    for (int i = 1; i < 4; i++)
      ++lastGroup[i];
    if (group >= g)
      ++group;
    return g;
  }
  void ShowGroup(int g, int index) {
    if (group != g) firstRow = 0;
    group = g;
    if (group >= customStart && group < begin[1])
      areaName->SetText(categories[group].c_str());
    else
      areaName->SetText("");
    auto it = std::find(shown.begin(), shown.end(), g);
    if (it != shown.end()) {
      list->Select(it - shown.begin());
      list->ScrollToSelection();
    }
    Select(index);
    grid->MakeFocus();
  }
  void Populate(const string &query) {
    list->DeselectAll();
    while (list->CountItems())
      delete list->RemoveItem(int32(0));
    shown.clear();
    vector<int> order;
    std::map<int, string> labels;
    for (const auto &area : profile.order[table]) {
      auto first = categories.begin() + begin[table],
           end = categories.begin() + begin[table + 1];
      auto it = std::find(first, end, area.category);
      if (it == end)
        continue;
      int idx = it - categories.begin();
      order.push_back(idx);
      labels[idx] = area.label;
    }
    for (int i = primary[table]; i < limit[table]; ++i)
      if (std::find(order.begin(), order.end(), i) == order.end())
        order.push_back(i);
    for (int i = begin[table]; i < begin[table + 1]; ++i)
      if ((!Expanded(i) || extras->Value() || !query.empty()) &&
          std::find(order.begin(), order.end(), i) == order.end())
        order.push_back(i);
    for (int i : order) {
      auto &title = labels.count(i) ? labels[i] : categories[i];
      if (title.find(query) == string::npos &&
          categories[i].find(query) == string::npos)
        continue;
      shown.push_back(i);
      list->AddItem(new BStringItem(title.c_str()));
    }
    if (shown.empty() && !query.empty()) {
      Populate("");
      status->SetText("일치하는 영역이 없습니다");
      return;
    }
    if (!shown.empty()) {
      bool restore = query.empty() &&
        std::find(shown.begin(), shown.end(), lastGroup[table]) != shown.end();
      ShowGroup(restore ? lastGroup[table] : shown.front(),
                restore ? lastIndex[table] : 0);
    }
  }
  void Switch(int t) {
    table = t;
    for (int i = 0; i < 4; i++)
      tabs[i]->SetEnabled(i != t);
    code->SetLabel(t == 2 ? "HNC" : t == 3 ? "KS" : "U+");
    if (Expanded(lastGroup[t])) extras->SetValue(1);
    search->SetText("");
    Populate("");
  }
  void Jump() {
    const char *s = code->Text();
    char *end = nullptr;
    bool unicode = (s[0] == 'U' || s[0] == 'u') && s[1] == '+';
    if (unicode)
      s += 2;
    unsigned long n = strtoul(s, &end, 16);
    int t = unicode      ? 1
            : table == 0 ? ((Current() >> 16) >= 0x12 ? 2 : 1)
                         : table;
    if (end == s || *end || n > 0x10ffff || (t >= 2 && n > 65535) ||
        (t < 2 && Utf8(n).empty())) {
      status->SetText("코드 값을 확인하세요.");
      return;
    }
    if (!unicode && t == 1 && table == 0 && n >= 0xe0bc && n <= 0xf8f7 &&
        renku_jamo(0x110000 + n)) {
      int i = begin[0];
      while (i < begin[1] && categories[i] != "옛한글 · 첫가끝")
        ++i;
      if (i < begin[1]) {
        lastGroup[0] = i;
        lastIndex[0] =
            std::lower_bound(groups[i].begin(), groups[i].end(), 0x110000 + n) -
            groups[i].begin();
        Switch(0);
        return;
      }
    }
    if (table == 0 && t == 1 && !unicode) {
      auto &here = groups[group];
      auto match = std::find(here.begin(), here.end(), n);
      if (match != here.end()) {
        Select(match-here.begin());
        grid->MakeFocus();
        return;
      }
      for (int g = primary[0]; g < begin[1]; ++g) {
        auto &values = groups[g];
        auto pos = std::find(values.begin(), values.end(), n);
        if (pos != values.end()) {
          lastGroup[0] = g;
          lastIndex[0] = pos - values.begin();
          Switch(0);
          return;
        }
      }
    }
    for (int i = begin[t]; i < begin[t + 1]; ++i) {
      auto &v = t < 2 ? groups[i] : source[i];
      if (t == 1 && i >= limit[1] && n >= 0xf0000 && n <= 0xf0855 &&
          categories[i] == "사용자 정의 확장 A" &&
          std::binary_search(groups[compatIndex].begin(),
                             groups[compatIndex].end(), n))
        continue;
      auto it = std::lower_bound(v.begin(), v.end(), n);
      if (it == v.end() || *it != n)
        continue;
      lastGroup[t] = i;
      lastIndex[t] = it - v.begin();
      Switch(t);
      return;
    }
    status->SetText("이 문자표에 등록되지 않은 코드입니다");
  }

  uint32 Current() const {
    return selected >= 0 && selected < int(groups[group].size())
               ? groups[group][selected]
               : 0;
  }
  int firstRow = 0;
  BCheckBox *extras, *magnify;
  class GridBar : public BScrollBar {
    CharacterPicker *owner;
  public:
    GridBar(CharacterPicker *p)
        : BScrollBar(PickerRect(719, 52, 734, 371), "문자 이동", nullptr, 0, 1,
                     B_VERTICAL), owner(p) {}
    void ValueChanged(float value) override {
      owner->firstRow = int(value);
      owner->grid->Invalidate();
    }
  };
  GridBar *bar;
  static bool Extension(const string &text) {
    return text.size() == 4 && (unsigned char)text[0] == 0xf0 &&
           (unsigned char)text[1] >= 0xa0 && (unsigned char)text[1] < 0xb0;
  }
  class Recent : public BView {
    CharacterPicker *owner;
  public:
    Recent(CharacterPicker *p) : BView(PickerRect(254, 379, 734, 410),
          "최근 사용한 문자", B_FOLLOW_NONE, B_WILL_DRAW | B_NAVIGABLE), owner(p) {
      SetViewColor(255,255,255);
      SetToolTip("최근 사용한 문자 선택");
    }
    void Draw(BRect) override {
      PushState();
      SetScale(Bounds().Width() / 480);
      auto &v = owner->groups[1];
      BFont font(be_plain_font);
      font.SetFamilyAndStyle("HCR Batang", nullptr);
      font.SetSize(18);
      SetFont(&font);
      for (int i = 0; i < 16; ++i) {
        SetHighColor(218,224,232);
        StrokeRect(BRect(i*30,0,i*30+30,31));
        if (i >= int(v.size())) continue;
        SetHighColor(26,35,52);
        auto text = owner->Glyph(v[i]);
        BFont face(font);
        if (Extension(text)) face.SetFamilyAndStyle("RenkuHanja", nullptr);
        owner->ApplyFace(face);
        SetFont(&face);
        if (!owner->PaintHFT(this,text,BRect(i*30,0,i*30+29,29),16)) DrawString(text.c_str(), BPoint(i*30+(30-StringWidth(text.c_str()))/2,22));
      }
      PopState();
    }
    void MouseDown(BPoint p) override {
      int i = int(p.x * 16 / Bounds().Width());
      if (i >= 0 && i < int(owner->groups[1].size()))
        owner->Append(owner->groups[1][i]);
    }
    void KeyDown(const char *s, int32 length) override {
      if (length == 1 && (s[0] == B_ENTER || s[0] == ' ') && !owner->groups[1].empty())
        owner->Append(owner->groups[1].front());
      else
        BView::KeyDown(s,length);
    }
  };
  Recent *recent;
  class Grid : public BView {
    CharacterPicker *owner;

  public:
    Grid(CharacterPicker *window)
        : BView(PickerRect(254, 52, 254 + columns * cellSize, 52 + rows * cellSize),
                "문자 선택", B_FOLLOW_NONE, B_WILL_DRAW | B_NAVIGABLE),
          owner(window) {
      SetViewColor(255, 255, 255);
    }
    void Draw(BRect) override {
      PushState();
      SetScale(Bounds().Width() / (columns * cellSize));
      BFont font(be_plain_font);
      font.SetSize(17);
      SetFont(&font);
      int start = owner->firstRow * columns;
      auto &v = owner->groups[owner->group];
      BFont zoomFont;
      string zoomText;
      BRect zoom;
      for (int i = 0; i < capacity; i++) {
        int x = i % columns * cellSize, y = i / columns * cellSize;
        BRect box(x, y, x + cellSize, y + cellSize);
        bool active = start + i == owner->selected && start + i < int(v.size());
        if (active)
          SetLowColor(36, 94, 192);
        else
          SetLowColor(255, 255, 255);
        FillRect(box, B_SOLID_LOW);
        SetHighColor(217, 224, 234);
        StrokeRect(box);
        if (start + i >= int(v.size()))
          continue;
        auto n = v[start + i];
        BFont f(font);
        if ((n >= 0xf0000 && n <= 0xf0855) || n >= 0x110000 ||
            (n >= 0xe0bc && n <= 0xf8f7) || (n >= 0x1100 && n <= 0x11ff)) {
          if (f.SetFamilyAndStyle("HCR Batang", nullptr) != B_OK)
            f.SetFamilyAndStyle("함초롬바탕", nullptr);
          f.SetSize(18);
        }
        auto text = owner->Glyph(n);
        // The bundled subset covers the supplementary CJK glyphs absent
        // from HCR Batang. Keep the original scalar in the document.
        if (Extension(text) && ((n >> 16) == 0x13 || owner->table == 0))
          f.SetFamilyAndStyle("RenkuHanja", nullptr);
        owner->ApplyFace(f);
        if (active && owner->magnify->Value() && !text.empty()) {
          zoomFont = f;
          zoomText = text;
          int left = std::clamp(x-19, 0, columns*cellSize-67);
          int top = std::clamp(y-19, 0, rows*cellSize-67);
          zoom = BRect(left,top,left+66,top+66);
        }
        SetFont(&f);
        float width = StringWidth(text.c_str());
        if (width > cellSize - 4) {
          f.SetSize(f.Size() * (cellSize - 4) / width);
          SetFont(&f);
        }
        if (active)
          SetHighColor(255, 255, 255);
        else
          SetHighColor(25, 35, 52);
        if (!owner->PaintHFT(this,text,box,16)) DrawString(
            text.c_str(),
            BPoint(x + (cellSize - StringWidth(text.c_str())) / 2, y + 21));
      }
      if (!zoomText.empty()) {
        zoomFont.SetSize(43);
        SetFont(&zoomFont);
        float w = StringWidth(zoomText.c_str());
        if (w > 61) {
          zoomFont.SetSize(43*61/w);
          SetFont(&zoomFont);
        }
        SetHighColor(36,94,192);
        FillRect(zoom);
        SetHighColor(255,255,255);
        if (!owner->PaintHFT(this,zoomText,zoom,56)) DrawString(zoomText.c_str(), BPoint(zoom.left+(66-StringWidth(zoomText.c_str()))/2,zoom.top+49));
      }
      PopState();
    }
    void MouseDown(BPoint p) override {
      p.x *= columns * cellSize / Bounds().Width();
      p.y *= rows * cellSize / Bounds().Height();
      if (p.x >= columns*cellSize || p.y >= rows*cellSize) return;
      int i = int(p.y) / cellSize * columns + int(p.x) / cellSize +
              owner->firstRow * columns;
      if (i < 0 || i >= int(owner->groups[owner->group].size()))
        return;
      MakeFocus();
      owner->Select(i);
      int32 clicks = 0;
      Window()->CurrentMessage()->FindInt32("clicks", &clicks);
      if (clicks == 2)
        owner->Append();
    }
    void MessageReceived(BMessage *m) override {
      float delta = 0;
      if (m->what == B_MOUSE_WHEEL_CHANGED &&
          m->FindFloat("be:wheel_delta_y", &delta) == B_OK) {
        owner->bar->SetValue(owner->firstRow + delta * 3);
        return;
      }
      BView::MessageReceived(m);
    }
    void KeyDown(const char *s, int32 length) override {
      if (length == 1) {
        int i = owner->selected;
        switch (s[0]) {
        case B_UP_ARROW:
          i -= columns;
          break;
        case B_DOWN_ARROW:
          i += columns;
          break;
        case B_LEFT_ARROW:
          --i;
          break;
        case B_RIGHT_ARROW:
          ++i;
          break;
        case B_PAGE_UP:
          i -= capacity;
          break;
        case B_PAGE_DOWN:
          i += capacity;
          break;
        case B_HOME:
          i = 0;
          break;
        case B_END:
          i = int(owner->groups[owner->group].size()) - 1;
          break;
        case ' ':
          owner->Append();
          return;
        case B_ENTER:
          Window()->PostMessage('pick');
          return;
        default:
          BView::KeyDown(s, length);
          return;
        }
        int count = int(owner->groups[owner->group].size());
        if (count && (s[0] == B_RIGHT_ARROW || s[0] == B_LEFT_ARROW))
          i = (i + count) % count;
        owner->Select(i);
        return;
      }
      BView::KeyDown(s, length);
    }
  };
  Grid *grid;
  void Select(int i) {
    auto &v = groups[group];
    selected = std::clamp(i, 0, std::max(0, int(v.size()) - 1));
    int total = (int(v.size()) + columns - 1) / columns;
    bar->SetRange(0, std::max(0, total - rows));
    bar->SetSteps(1,rows);
    bar->SetProportion(total > rows ? float(rows) / total : 1);
    firstRow = std::clamp(firstRow, std::max(0,selected/columns-rows+1),selected/columns);
    firstRow = std::min(firstRow, std::max(0,total-rows));
    bar->SetValue(firstRow);
    uint32 n = Current();
    char buf[96];
    lastGroup[table] = group;
    lastIndex[table] = selected;
    snprintf(buf, sizeof(buf), (n > 0xffff && n < 0x110000) ? "%06X" : "%04X",
             unsigned(table >= 2 && !v.empty() ? source[group][selected]
                      : n >= 0x110000 ? n & 65535
                                      : n));
    code->SetLabel(table == 2          ? "HNC"
                   : table == 3        ? "KS"
                   : (n >> 16) == 0x11 ? "PUA"
                   : (n >> 16) >= 0x12 ? "HNC"
                                       : "U+");
    code->SetText((n || (table >= 2 && !v.empty())) ? buf : "");
    snprintf(buf, sizeof(buf), "U+%04X    ·    %d / %d   ·   %d자", unsigned(n),
             v.empty() ? 0 : selected / capacity + 1,
             int(v.size() + capacity - 1) / capacity, int(v.size()));
    if ((n >> 16) == 0x13) {
      snprintf(buf, sizeof(buf), "HNC %04X · %d / %d",
               unsigned(n & 65535), selected / capacity + 1,
               int(v.size() + capacity - 1) / capacity);
    } else if (n >= 0x110000) {
      string label;
      for (auto j = renku_jamo(n); j; j >>= 16) {
        char hex[16];
        snprintf(hex, sizeof(hex), "%04X ", unsigned(j & 65535));
        label += hex;
      }
      snprintf(buf, sizeof(buf), "U+%s · %d / %d · %d자", label.c_str(),
               selected / capacity + 1, int(v.size() + capacity - 1) / capacity,
               int(v.size()));
    }
    status->SetText(v.empty() ? "등록된 문자가 없습니다" : !n ? "미배정 코드" : buf);
    star->SetLabel(std::find(groups[2].begin(), groups[2].end(), n) ==
                           groups[2].end()
                       ? "☆ 등록"
                       : "★ 해제");
    moveLeft->SetEnabled(Editable() && selected > 0);
    moveRight->SetEnabled(Editable() && selected+1 < int(v.size()));
    editArea->SetEnabled(Editable());
    resetArea->SetEnabled(originals.count(group) != 0);
    removeChar->SetEnabled(Editable() && n);
    grid->Invalidate();
  }
  string draft, previewText;
  string Pending() const {
    string current = input->Text();
    if (current == previewText)
      return draft;
    // Preserve the first/medial/final sequences when editing beside a
    // precomposed preview glyph in the text control.
    auto original = Codes(draft);
    size_t a = 0, b = current.size(), l = 0, r = original.size();
    string prefix, suffix;
    while (l < r) {
      auto span = Glyph(original[l]);
      if (current.compare(a, span.size(), span) != 0)
        break;
      prefix += Utf8(original[l++]);
      a += span.size();
    }
    while (r > l) {
      auto span = Glyph(original[r - 1]);
      if (b - a < span.size() ||
          current.compare(b - span.size(), span.size(), span) != 0)
        break;
      b -= span.size();
      --r;
    }
    for (; r < original.size(); r++)
      suffix += Utf8(original[r]);
    return prefix + current.substr(a, b - a) + suffix;
  }
  void ShowPreview() {
    input->SetText(previewText.c_str());
    BFont base(be_plain_font);
    if (base.SetFamilyAndStyle("HCR Batang", nullptr) != B_OK)
      base.SetFamilyAndStyle("함초롬바탕", nullptr);
    base.SetSize(17 * PickerScale());
    auto view = input->TextView();
    bool explicitFace = ApplyFace(base);
    view->SetFontAndColor(0, view->TextLength(), &base);
    if (explicitFace) return;
    BFont extension(base);
    if (extension.SetFamilyAndStyle("RenkuHanja", nullptr) != B_OK) return;
    for (size_t i=0; i+4<=previewText.size(); ++i)
      if ((unsigned char)previewText[i] == 0xf0 && Extension(previewText.substr(i,4)))
        view->SetFontAndColor(i,i+4,&extension);
  }
  void Append(uint32 fromRecent = 0) {
    if (!fromRecent && !Current())
      return;
    string s = Pending() + Utf8(fromRecent ? fromRecent : Current());
    draft = s;
    previewText.clear();
    for (auto n : Codes(s))
      previewText += Glyph(n);
    ShowPreview();
    if (!fromRecent) Select(selected);
    grid->MakeFocus();
  }

public:
  CharacterPicker(BWindow *target, int32 dest, vector<string> names)
      : BWindow(PickerRect(0, 0, 758, 654), "문자표", B_MODAL_WINDOW_LOOK,
                B_MODAL_APP_WINDOW_FEEL,
                B_NOT_RESIZABLE | B_NOT_ZOOMABLE | B_CLOSE_ON_ESCAPE),
        receiver(target), destination(dest), faces(std::move(names)) {
    Group("자주 쓰는 기호", "※·○●□■△▲▽▼◇◆◎☆★☎☞✓✔☐☑☒◌◯♥♡♠♣♦♤♧♢♪♫♬♭♯☀☁☂☃☏〒㈜㉿㏇"
                            "™©®…―「」『』〈〉《》【】‘’“”±×÷≠≤≥℃°");
    Group("최근 사용", "");
    Group("사용자 문자표", "");
    Catalogs();
    if (const char *home = getenv("HOME")) {
      settings = string(home) + "/config/settings/RenkuHWP-characters";
      std::ifstream in(settings);
      string line;
      for (int g : {1, 2})
        if (std::getline(in, line))
          groups[g] = Codes(line);
      while (std::getline(in, line)) {
        auto pos = line.find('\t');
        if (pos == string::npos)
          continue;
        int g = UserArea(line.substr(0, pos));
        if (g >= 0)
          groups[g] = Codes(line.substr(pos + 1));
      }
    }
    auto base = new BView(Bounds(), "문자표", B_FOLLOW_ALL, B_WILL_DRAW);
    base->SetViewColor(246, 248, 251);
    AddChild(base);
    const char *labels[] = {"사용자 문자표", "유니코드 문자표",
                            "한/글(HNC) 문자표", "완성형(KS) 문자표"};
    for (int i = 0; i < 4; i++) {
      float x = 16 + 182 * i;
      tabs[i] = new BButton(PickerRect(x, 12, x + 174, 44), labels[i], labels[i],
                            new BMessage('tab0' + i));
      base->AddChild(tabs[i]);
    }
    auto pane =
        new BView(PickerRect(0, 48, 758, 654), "내용", B_FOLLOW_ALL, B_WILL_DRAW);
    pane->SetViewColor(246, 248, 251);
    base->AddChild(pane);
    search = new BTextControl(PickerRect(16, 12, 238, 40), "areaName", "영역 찾기",
                              "", new BMessage('find'));
    search->SetDivider(68 * PickerScale());
    pane->AddChild(search);
    auto fonts = new BPopUpMenu("문자표 글꼴");
    for (int32 i = -1; i < int32(faces.size()); ++i) {
      auto select = new BMessage('cfon');
      select->AddInt32("id", i);
      auto item = new BMenuItem(i < 0 ? "자동 글꼴" : faces[i].c_str(), select);
      fonts->AddItem(item);
      if (i < 0) item->SetMarked(true);
    }
    auto family = new BMenuField(PickerRect(254,12,435,40),"pickerFont",nullptr,fonts,true);
    family->SetDivider(0);
    family->SetToolTip(dest ? "미리 보기 글꼴" : "문자표와 본문·표 셀에 넣을 글꼴");
    pane->AddChild(family);
    status = new BStringView(PickerRect(440, 12, 734, 40), "page", "");
    status->SetAlignment(B_ALIGN_RIGHT);
    pane->AddChild(status);
    list = new BListView(PickerRect(16, 52, 221, 372), "영역",
                         B_SINGLE_SELECTION_LIST, B_FOLLOW_NONE);
    pane->AddChild(
        new BScrollView("목록", list, B_FOLLOW_NONE, 0, false, true));
    BFont areaFont(be_plain_font);
    if (areaFont.SetFamilyAndStyle("HCR Batang", nullptr) == B_OK)
      list->SetFont(&areaFont);
    list->SetSelectionMessage(new BMessage('area'));
    grid = new Grid(this);
    pane->AddChild(grid);
    bar = new GridBar(this);
    pane->AddChild(bar);
    recent = new Recent(this);
    pane->AddChild(recent);
    pane->AddChild(new BStringView(PickerRect(16,380,238,409),"최근","최근 사용한 문자"));
    magnify = new BCheckBox(PickerRect(16,420,232,449),"zoom","선택 문자 확대",new BMessage('zoom'));
    extras = new BCheckBox(PickerRect(16,463,235,493),"extra","추가 영역 보기",new BMessage('more'));
    pane->AddChild(magnify);
    pane->AddChild(extras);
    auto button = [&](float x, float y, float w, const char *name,
                      uint32 what) {
      auto b = new BButton(PickerRect(x + 60, y, x + w + 60, y + 30), name, name,
                           new BMessage(what));
      pane->AddChild(b);
      return b;
    };
    code = new BTextControl(PickerRect(254, 420, 374, 450), "code", "U+", "",
                            new BMessage('goto'));
    code->SetDivider(39 * PickerScale());
    pane->AddChild(code);
    button(321, 420, 62, "이동", 'goto');
    star = button(391, 420, 88, "☆ 등록", 'star');
    button(490, 420, 84, "이전", 'back');
    button(585, 420, 89, "다음", 'next');
    input = new BTextControl(PickerRect(16, 505, 734, 535), "input", "입력 문자", "",
                             new BMessage('pick'));
    input->SetDivider(89 * PickerScale());
    pane->AddChild(input);
    BFont preview(be_plain_font);
    if (preview.SetFamilyAndStyle("HCR Batang", nullptr) != B_OK)
      preview.SetFamilyAndStyle("함초롬바탕", nullptr);
    preview.SetSize(17 * PickerScale());
    input->TextView()->SetStylable(true);
    input->TextView()->SetFontAndColor(&preview);
    areaName = new BTextControl(PickerRect(16, 550, 228, 580), "custom",
                                "사용자 영역", "", new BMessage('uadd'));
    areaName->SetDivider(80 * PickerScale());
    pane->AddChild(areaName);
    button(176, 550, 90, "영역에 등록", 'uadd');
    removeChar = button(272, 550, 92, "등록 해제", 'udel');
    grid->SetToolTip("두 번 클릭 또는 스페이스로 문자 추가");
    button(398, 550, 84, "선택", 'plus');
    button(493, 550, 84, "취소", B_QUIT_REQUESTED);
    button(588, 550, 86, "넣기", 'pick');
    for (int t = 0; t < 4; ++t)
      lastGroup[t] = primary[t];
    for (int t = 0; t < 4; t++) {
      for (const auto &a : profile.order[t]) {
        auto it = std::find(categories.begin() + begin[t],
                            categories.begin() + begin[t + 1], a.category);
        if (it != categories.begin() + begin[t + 1]) {
          lastGroup[t] = it - categories.begin();
          break;
        }
      }
    }
    moveLeft = button(194, 462, 104, "◀", 'movl');
    moveRight = button(302, 462, 104, "▶", 'movr');
    editArea = button(410, 462, 130, "문자 영역 고치기", 'edit');
    resetArea = button(544, 462, 130, "영역 초기화", 'rset');
    for (const auto &key : std::initializer_list<std::pair<char,uint32>>{
        {'m','zoom'}, {'c','grid'}, {'u','code'}, {'h','code'}, {'k','code'}, {'t','list'}, {'q','hist'},
        {'g','type'}, {'s','plus'}, {'r','uadd'}, {'d','pick'},
        {'p','movl'}, {'n','movr'}, {'e','edit'}})
      AddShortcut(key.first, 0, new BMessage(key.second));
    moveLeft->SetToolTip("문자를 왼쪽으로 이동 (Alt+P)");
    moveRight->SetToolTip("문자를 오른쪽으로 이동 (Alt+N)");
    editArea->SetToolTip("입력 문자에서 현재 배열을 고치고 다시 눌러 적용 (Alt+E)");
    resetArea->SetToolTip("현재 영역을 한글 2022 순서로 되돌리기");
    magnify->SetToolTip("선택 문자 확대 (Alt+M)");
    magnify->SetViewColor(pane->ViewColor());
    extras->SetViewColor(pane->ViewColor());
    extras->SetToolTip("옛한글 조합형과 추가 유니코드 영역 표시");
    Switch(LoadLayout());
    CenterIn(target->Frame());
    MoveOnScreen();
  }
  bool QuitRequested() override {
    SaveLayout();
    return true;
  }
  void MessageReceived(BMessage *m) override {
    if (m->what >= 'tab0' && m->what <= 'tab3') {
      Switch(m->what - 'tab0');
      return;
    }
    switch (m->what) {
    case 'cfon': {
      int32 id;
      if (m->FindInt32("id", &id) != B_OK || id < -1 || id >= int32(faces.size())) return;
      draft = Pending();
      previewText.clear();
      for (auto n : Codes(draft)) previewText += Glyph(n);
      faceIndex = id;
      ShowPreview();
      grid->Invalidate();
      recent->Invalidate();
      grid->MakeFocus();
      return;
    }
    case 'code': 
      code->MakeFocus();
      code->TextView()->SelectAll();
      return;
    case 'grid': grid->MakeFocus(); return;
    case 'list': list->MakeFocus(); return;
    case 'hist': recent->MakeFocus(); return;
    case 'type': input->MakeFocus(); return;
    case 'edit': {
      if (!Editable()) {
        status->SetText("사용자 문자표에서 영역을 선택하세요");
        return;
      }
      if (Pending().empty()) {
        draft.clear();
        previewText.clear();
        for (auto n : groups[group]) {
          draft += Utf8(n);
          previewText += Glyph(n);
        }
        ShowPreview();
        input->MakeFocus();
        status->SetText("입력 문자를 고친 뒤 영역 고치기를 다시 누르세요");
      } else {
        auto changed = Codes(Pending());
        if (changed.empty()) return;
        if ((new BAlert("문자 영역", (categories[group] + " 영역을 입력 문자로 교체할까요?").c_str(),
                        "취소","교체"))->Go() != 1) return;
        if (group < limit[0]) originals.emplace(group,groups[group]);
        groups[group] = std::move(changed);
        draft.clear();
        previewText.clear();
        input->SetText("");
        Select(0);
        Save();
      }
      return;
    }
    case 'movl':
    case 'movr': {
      if (!Editable() || !Current()) return;
      auto &v = groups[group];
      int dest = selected + (m->what == 'movl' ? -1 : 1);
      if (dest < 0 || dest >= int(v.size())) return;
      if (group < limit[0]) originals.emplace(group,v);
      std::swap(v[selected],v[dest]);
      Select(dest);
      Save();
      return;
    }
    case 'rset': {
      auto it = originals.find(group);
      if (it == originals.end()) {
        status->SetText("수정한 기본 사용자 영역을 선택하세요");
        return;
      }
      if ((new BAlert("문자 영역", "현재 영역의 원래 배열을 복원할까요?", "취소", "복원"))->Go() != 1) return;
      groups[group] = std::move(it->second);
      originals.erase(it);
      Select(0);
      Save();
      return;
    }
    case 'zoom':
      if (!m->HasPointer("source")) magnify->SetValue(!magnify->Value());
      grid->Invalidate();
      return;
    case 'more':
      Populate(search->Text());
      return;
    case 'uadd': {
      auto pending = Codes(Pending());
      if (pending.empty() && Current())
        pending.push_back(Current());
      if (pending.empty())
        return;
      int g = UserArea(areaName->Text());
      if (g < 0 && Editable() && group < limit[0] &&
          (string(areaName->Text()).empty() || categories[group] == areaName->Text())) {
        g = group;
        originals.emplace(g,groups[g]);
      }
      if (g < 0) {
        status->SetText("새 사용자 영역 이름을 입력하세요");
        return;
      }
      auto &v = groups[g];
      for (auto n : pending)
        if (std::find(v.begin(), v.end(), n) == v.end())
          v.push_back(n);
      Save();
      lastGroup[0] = g;
      lastIndex[0] = int(v.size()) - 1;
      Switch(0);
      return;
    }
    case 'udel': {
      if (!Editable() || !Current()) {
        status->SetText("사용자 영역에서 문자를 선택하세요");
        return;
      }
      if (group < limit[0]) originals.emplace(group,groups[group]);
      groups[group].erase(groups[group].begin() + selected);
      Save();
      Select(selected);
      return;
    }
    case 'find':
      Populate(search->Text());
      return;
    case 'area': {
      int i = list->CurrentSelection();
      if (i >= 0 && i < int(shown.size()) && shown[i] != group)
        ShowGroup(shown[i], 0);
      return;
    }
    case 'back':
      Select(selected - capacity);
      return;
    case 'next':
      Select(selected + capacity);
      return;
    case 'plus':
      Append();
      return;
    case 'star': {
      auto n = Current();
      if (!n)
        return;
      auto &v = groups[2];
      auto i = std::find(v.begin(), v.end(), n);
      if (i == v.end())
        Remember(v, n, 2048);
      else
        v.erase(i);
      Save();
      Select(selected);
      return;
    }
    case 'goto':
      Jump();
      return;
    case 'pick': {
      string s = Pending();
      if (s.empty())
        s = Utf8(Current());
      if (s.empty())
        return;
      for (auto n : Codes(s))
        Remember(groups[1], n, 72);
      Save();
      BMessage msg('chrs');
      msg.AddString("symbol", s.c_str());
      msg.AddInt32("destination", destination);
      msg.AddInt32("fontIndex", faceIndex);
      receiver.SendMessage(&msg);
      PostMessage(B_QUIT_REQUESTED);
      return;
    }
    }
    BWindow::MessageReceived(m);
  }
};
