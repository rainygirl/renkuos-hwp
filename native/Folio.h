#include <CheckBox.h>

// The page number dialog is separate from inline header/footer editing.
class FolioPanel : public BWindow {
protected:
  BMessenger target;
  BView *panel;
  FolioPanel(BWindow *owner, BRect frame, const char *title)
      : BWindow(frame, title, B_TITLED_WINDOW_LOOK, B_MODAL_SUBSET_WINDOW_FEEL,
                B_NOT_RESIZABLE | B_NOT_ZOOMABLE | B_CLOSE_ON_ESCAPE),
        target(owner) {
    AddToSubset(owner);
    MoveOnScreen();
    panel = new BView(Bounds(), title, B_FOLLOW_ALL, B_WILL_DRAW);
    panel->SetViewColor(234, 241, 250);
    AddChild(panel);
  }
  BPopUpMenu *Menu(BRect frame, const char *title, float divider,
                   const vector<string> &labels, int selected) {
    auto menu = new BPopUpMenu(title);
    for (auto &label : labels)
      menu->AddItem(new BMenuItem(label.c_str(), new BMessage('pick')));
    auto field = new BMenuField(frame, title, title, menu, true);
    panel->AddChild(field);
    field->SetDivider(Ui(divider));
    menu->SetTargetForItems(this);
    menu->ItemAt(selected)->SetMarked(true);
    return menu;
  }
  BButton *Button(float x, float y, const char *title, uint32 code) {
    auto button = new BButton(UiRect(x, y, x + 76, y + 28), title, title,
                              new BMessage(code));
    panel->AddChild(button);
    return button;
  }
  int Selected(BPopUpMenu *menu) { return menu->IndexOf(menu->FindMarked()); }
};
struct BandResult {
  string before, after;
};
class BandEditor : public BView {
  BView *panel = this;
  float rowScale;
  Page *sheet;
  BWindow *owner;
  BButton *Icon(float x, int cell, const char *hint, uint32 code,
                bool right = false, bool menu = false) {
    auto mode = right ? B_FOLLOW_RIGHT | B_FOLLOW_TOP : B_FOLLOW_NONE;
    auto button = new ToolButton(RowRect(rowScale, x, 3, x + (menu ? 44 : 34), 34), cell,
                                 hint, code, hint, mode, menu);
    AddChild(button);
    return button;
  }
  int Selected(BPopUpMenu *menu) { return menu->IndexOf(menu->FindMarked()); }

  bool header, exists = false, xml;
  int scope = 0, visibleScope = 0, section;
  string bytes, original, filename;
  std::shared_ptr<BandResult> result;
  BandText *field;
  BandCanvas *canvas;
  int page;
  BButton *remove, *resize, *eraseSelection;
  BStringView *hint;
  BPopUpMenu *range;
  BFilePanel *picker;
  BTextControl *width, *height;
  vector<string> uploads;
  bool ReadBand(int choice) {
    Job j(bytes, section);
    j.op.kind = 28;
    j.op.a = header;
    j.op.b = std::max(0, choice);
    j.op.index = choice < 0;
    j.op.para = page;
    if (!j.Execute() || j.output.size() < 2) {
      Alert(j.output);
      return false;
    }
    visibleScope = j.output[0];
    if (choice < 0)
      choice = visibleScope;
    range->ItemAt(choice)->SetMarked(true);
    exists = j.output[1] != 0;
    remove->SetEnabled(exists);
    original = j.output.substr(2);
    scope = choice;
    uploads.clear();
    field->SetDoesUndo(false);
    field->Reset(original);
    field->SetDoesUndo(true);
    field->Select(field->TextLength(), field->TextLength());
    field->MakeFocus();
    Preview();
    return true;
  }
  string Selection() {
    int32 a, b;
    field->GetSelection(&a, &b);
    return field->Decode(string(field->Text() + a, b - a));
  }
  string PictureID() {
    string t = Selection();
    string prefix = "⟦그림 ";
    if (t.find(prefix) != 0 || t.find("⟧") + strlen("⟧") != t.size())
      return "";
    auto stop = t.find(' ', prefix.size());
    if (stop == string::npos)
      return "";
    return t.substr(prefix.size(), stop - prefix.size());
  }
  void Insert(const string &source) {
    string value = field->Encode(source);
    int32 a, b;
    field->GetSelection(&a, &b);
    field->MakeFocus();
    if (a != b)
      field->Delete(a, b);
    field->Insert(a, value.c_str(), value.size());
    field->Select(a + value.size(), a + value.size());
    field->ScrollToSelection();
    Preview();
  }
  void Picture(string id) {
    double w = atof(width->Text()), h = atof(height->Text());
    if (!(w > 0 && w <= 1058 && h > 0 && h <= 1058)) {
      Alert("폭과 높이를 mm 단위로 입력하세요.");
      return;
    }
    char v[128];
    snprintf(v, sizeof v, "⟦그림 %s %.2f×%.2f⟧", id.c_str(), w, h);
    bool resizing = !PictureID().empty();
    Insert(v);
    if (resizing) {
      int32 a, b;
      field->GetSelection(&a, &b);
      field->Select(b - 3, b);
    }
  }
  void Pack(string &data) {
    data.push_back(0);
    data += filename;
    data.push_back(0);
    for (auto &img : uploads) {
      uint32 n = img.size();
      data.append(reinterpret_cast<const char *>(&n), 4);
      data += img;
    }
  }
  void Preview() {
    string data = field->Value();
    Pack(data);
    Job j(bytes, section);
    j.op.kind = 34;
    j.op.a = header;
    j.op.b = scope;
    j.op.para = page;
    j.op.index = exists && scope == visibleScope && field->Value() == original;
    j.op.value = data.data();
    j.op.len = data.size();
    j.hwpx = xml;
    bool ok = sheet->Preview(j);
    string error;
    if (!ok) {
      hint->SetText(j.output.c_str());
      canvas->Present(j);
      return;
    }
    if (!sheet->Accept(j, page, j.op.cell, error)) {
      hint->SetText(error.c_str());
      return;
    }
    canvas->Present(j);
  }

public:
  void InsertSymbols(const string &s) { Insert(s); }
  bool Apply(bool erase) {
    string data = field->Value();
    if (!erase && original == data)
      return true;
    bool rich = !erase && (data.find("⟦") != string::npos ||
                           original.find("⟦") != string::npos);
    if (rich)
      Pack(data);
    Job j(bytes, section);
    j.op.kind = rich ? 32 : 29;
    j.op.index = erase;
    j.op.a = header;
    j.op.b = scope;
    j.hwpx = xml;
    j.op.value = data.data();
    j.op.len = data.size();
    if (!j.Execute()) {
      Alert(j.output);
      return false;
    }
    result->before = std::move(bytes);
    result->after = std::move(j.output);
    return true;
  }
  BandEditor(BWindow *window, Page *view, BRect frame, bool head, int s,
             string data, const string &path,
             std::shared_ptr<BandResult> output)
      : BView(frame, "쪽 도구", B_FOLLOW_LEFT_RIGHT | B_FOLLOW_TOP,
              B_WILL_DRAW | B_PULSE_NEEDED),
        sheet(view), owner(window), header(head), xml(Ends(path, ".hwpx")),
        section(s), bytes(std::move(data)),
        filename(path.empty() ? "새 문서.hwp" : BPath(path.c_str()).Leaf()),
        result(output), page(view->index) {
    SetViewColor(247, 249, 253);
    rowScale = std::min(UiScale(), Bounds().Width() / 1010.f);
    float w = Bounds().Width() / rowScale, y = 5, tools = 5;
    auto menu = new BPopUpMenu("범위");
    for (auto label : {"양쪽", "짝수 쪽", "홀수 쪽"})
      menu->AddItem(new BMenuItem(label, new BMessage('pick')));
    auto scopeField = new BMenuField(RowRect(rowScale, 10, 6, 171, 35), "범위",
                                     head ? "머리말" : "꼬리말", menu, true);
    scopeField->SetDivider(Ui(58));
    AddChild(scopeField);
    menu->ItemAt(0)->SetMarked(true);
    range = menu;
    hint = new BStringView(RowRect(rowScale, 645, y, w - 166, y + 28), "selection", "");
    panel->AddChild(hint);
    hint->SetResizingMode(B_FOLLOW_LEFT_RIGHT | B_FOLLOW_TOP);
    hint->SetHighColor(27, 88, 159);
    remove = Icon(w - 147, TrashIcon, head ? "머리말 지우기" : "꼬리말 지우기",
                  'drop', true);
    Icon(w - 94, CancelIcon, "변경 취소", 'bcxl', true);
    Icon(w - 48, FinishIcon, "편집 끝내고 본문으로  (Esc)", 'band', true);
    Icon(192, PictureIcon, "그림 넣기 또는 선택한 그림 교체", 'bpic');
    width = new BTextControl(RowRect(rowScale, 238, tools + 1, 322, tools + 30), "width",
                             "폭", "14", nullptr);
    width->SetDivider(Ui(24));
    panel->AddChild(width);
    height = new BTextControl(RowRect(rowScale, 332, tools + 1, 433, tools + 30), "height",
                              "높이", "7", nullptr);
    height->SetDivider(Ui(36));
    panel->AddChild(height);
    panel->AddChild(
        new BStringView(RowRect(rowScale, 438, tools, 467, tools + 27), "unit", "mm"));
    resize = Icon(474, ResizeIcon, "선택한 그림에 폭과 높이 적용", 'bsiz');
    Icon(533, FieldIcon, "필드 넣기 또는 변경", 'bfld', false, true);
    eraseSelection = Icon(592, EraserIcon, "선택한 내용만 지우기", 'bdel');
    resize->SetEnabled(false);
    eraseSelection->SetEnabled(false);
    field = new BandText(BRect(-10000, 0, -9200, 600), "input",
                         BRect(0, 0, 798, 599), B_FOLLOW_NONE,
                         B_WILL_DRAW | B_NAVIGABLE);
    panel->AddChild(field);
    canvas = new BandCanvas(sheet, field, head);
    BMessenger self(owner);
    BMessage picked('bimg');
    picker = new BFilePanel(B_OPEN_PANEL, &self, nullptr, B_FILE_NODE, false,
                            &picked, nullptr, true);
  }
  ~BandEditor() {
    delete picker;
    delete canvas;
  }
  bool Begin() {
    range->SetTargetForItems(owner);
    if (!ReadBand(-1))
      return false;
    sheet->band = canvas;
    return true;
  }
  void Pulse() override { canvas->Pulse(); }
  void Draw(BRect) override {
    SetHighColor(205, 216, 231);
    for (float x : {181.f, 520.f, 637.f, Bounds().right / rowScale - 103})
      StrokeLine(BPoint(x * rowScale, Ui(7)), BPoint(x * rowScale, Ui(31)));
    StrokeLine(Bounds().LeftBottom(), Bounds().RightBottom());
  }
  void MessageReceived(BMessage *m) override {
    switch (m->what) {
    case 'live':
      Preview();
      return;
    case 'bsdr': {
      float w, h;
      if (m->FindFloat("w", &w) == B_OK && m->FindFloat("h", &h) == B_OK &&
          !PictureID().empty()) {
        char value[32];
        snprintf(value, sizeof value, "%.2f", w);
        width->SetText(value);
        snprintf(value, sizeof value, "%.2f", h);
        height->SetText(value);
        Picture(PictureID());
      }
      return;
    }
    case 'sync': {
      auto t = Selection();
      eraseSelection->SetEnabled(!t.empty());
      resize->SetEnabled(!PictureID().empty());
      auto id = PictureID();
      if (!id.empty())
        hint->SetText("그림 · 모서리를 끌어 크기 변경");
      else if (t == "⟦쪽 번호⟧")
        hint->SetText("필드 · 쪽 번호");
      else if (t == "⟦전체 쪽수⟧")
        hint->SetText("필드 · 전체 쪽수");
      else if (t == "⟦파일 이름⟧")
        hint->SetText("필드 · 파일 이름");
      else
        hint->SetText("");
      if (!id.empty()) {
        auto left = t.find(' ', strlen("⟦그림 "));
        auto mid = t.find("×", left);
        auto right = t.find("⟧");
        if (mid != string::npos && right > mid) {
          width->SetText(t.substr(left + 1, mid - left - 1).c_str());
          height->SetText(
              t.substr(mid + strlen("×"), right - mid - strlen("×")).c_str());
        }
      }
      return;
    }
    case 'bsiz': {
      auto id = PictureID();
      if (id.empty())
        Alert("크기를 바꿀 그림을 클릭하세요.");
      else
        Picture(id);
      return;
    }
    case 'bpic':
      picker->Show();
      return;
    case 'bimg': {
      entry_ref ref;
      if (m->FindRef("refs", &ref) == B_OK) {
        string image;
        if (!Read(BPath(&ref).Path(), image) ||
            image.size() > 32 * 1024 * 1024 ||
            !(image.compare(0, 4, "\x89PNG") == 0 ||
              image.compare(0, 2, "\xff\xd8") == 0)) {
          Alert("32 MB 이하의 PNG 또는 JPEG 파일을 선택하세요.");
          return;
        }
        string id = "+" + std::to_string(uploads.size());
        uploads.push_back(std::move(image));
        Picture(id);
      }
      return;
    }
    case 'bfld': {
      BPopUpMenu menu("필드", false, false);
      for (auto name : {"쪽 번호", "전체 쪽수", "파일 이름"})
        menu.AddItem(new BMenuItem(name, nullptr));
      BPoint at(533, 36);
      panel->ConvertToScreen(&at);
      auto item = menu.Go(at, false, true);
      if (item)
        Insert(string("⟦") + item->Label() + "⟧");
      return;
    }
    case 'bdel':
      if (!Selection().empty())
        Insert("");
      return;
    case 'pick': {
      int next = Selected(range);
      if (next != scope) {
        bool discard =
            original == field->Value() ||
            (new BAlert("편집",
                        "입력한 내용을 버리고 적용 범위를 바꾸시겠습니까?",
                        "취소", "버리기"))
                    ->Go() == 1;
        if (!discard || !ReadBand(next))
          range->ItemAt(scope)->SetMarked(true);
      }
      return;
    }
    }
    BView::MessageReceived(m);
  }
};
class NumberPanel : public FolioPanel {
  BPopUpMenu *position, *style;
  BCheckBox *dash;
  BStringView *example;
  vector<string> formats = {
      "1, 2, 3",    "①, ②, ③",    "I, II, III", "i, ii, iii", "A, B, C",
      "a, b, c",    "Ⓐ, Ⓑ, Ⓒ",    "ⓐ, ⓑ, ⓒ",    "가, 나, 다", "㉮, ㉯, ㉰",
      "ㄱ, ㄴ, ㄷ", "㉠, ㉡, ㉢", "일, 이, 삼", "一, 二, 三", "㊀, ㊁, ㊂",
      "갑, 을, 병", "甲, 乙, 丙"};
  void Preview() {
    int p = Selected(position);
    string t = formats.at(Selected(style));
    t = t.substr(0, t.find(','));
    if (dash->Value())
      t = "- " + t + " -";
    example->SetText(p ? t.c_str() : "번호 없음");
    example->SetAlignment(p == 1 || p == 4 || p >= 9 ? B_ALIGN_LEFT
                          : p == 3 || p == 6 || p == 7 || p == 8
                              ? B_ALIGN_RIGHT
                              : B_ALIGN_CENTER);
    example->MoveTo(Ui(10), Ui((p >= 1 && p <= 3) || p == 7 || p == 9 ? 10 : 119));
  }

public:
  NumberPanel(BWindow *owner, int s, const string &current)
      : FolioPanel(owner, UiRect(0, 0, 446, 233), "쪽 번호 매기기 — RenkuHWP") {
    BRect r = owner->Frame();
    MoveTo(r.left + (r.Width() - Bounds().Width()) / 2, r.top + (r.Height() - Bounds().Height()) / 2);
    MoveOnScreen();
    int p = (uint8)current[0], f = (uint8)current[1];
    string title = std::to_string(s + 1) + "구역  ·  번호 위치와 모양";
    auto label =
        new BStringView(UiRect(18, 12, 258, 37), "title", title.c_str());
    panel->AddChild(label);
    label->SetFont(be_bold_font);
    position = Menu(UiRect(18, 52, 252, 82), "위치", 64,
                    {"없음", "위 왼쪽", "위 가운데", "위 오른쪽", "아래 왼쪽",
                     "아래 가운데", "아래 오른쪽", "위 바깥쪽", "아래 바깥쪽",
                     "위 안쪽", "아래 안쪽"},
                    p > 0 && p <= 10 ? p : 5);
    style = Menu(UiRect(18, 94, 252, 124), "모양", 64, formats, f <= 16 ? f : 0);
    dash = new BCheckBox(UiRect(18, 137, 244, 163), "dash", "줄표 넣기",
                         new BMessage('pick'));
    panel->AddChild(dash);
    dash->SetValue(current[2] != 0);
    auto sheet = new BView(UiRect(270, 19, 425, 174), "sheet", B_FOLLOW_NONE,
                           B_WILL_DRAW);
    panel->AddChild(sheet);
    sheet->SetViewColor(255, 255, 255);
    for (int i = 0; i < 8; i++) {
      auto line =
          new BView(UiRect(13, 43 + 10 * i, i == 7 ? 80 : 142, 44 + 10 * i),
                    "line", B_FOLLOW_NONE, B_WILL_DRAW);
      sheet->AddChild(line);
      line->SetViewColor(210, 220, 234);
    }
    example = new BStringView(UiRect(10, 10, 145, 35), "sample", "");
    sheet->AddChild(example);
    example->SetViewColor(255, 255, 255);
    example->SetHighColor(24, 97, 193);
    example->SetFont(be_bold_font);
    Button(264, 189, "취소", B_QUIT_REQUESTED);
    Button(350, 189, "적용", 'numa')->MakeDefault(true);
    Preview();
  }
  void MessageReceived(BMessage *m) override {
    if (m->what == 'pick') {
      Preview();
      return;
    }
    if (m->what == 'numa') {
      BMessage out('nset');
      out.AddInt32("a", Selected(position));
      out.AddInt32("b", Selected(style));
      out.AddInt32("index", dash->Value());
      target.SendMessage(&out);
      PostMessage(B_QUIT_REQUESTED);
      return;
    }
    FolioPanel::MessageReceived(m);
  }
};
