#pragma once
#include <RadioButton.h>
#include <array>

// Width and height follow the displayed orientation. All measurements exchanged
// with the Rust bridge are HWPUNIT; only the text fields use millimetres.
using PaperValues = std::array<uint32_t, 11>;
static constexpr double unitsPerMM = 7200. / 25.4;
static constexpr struct SheetSize {
  const char *name;
  uint32_t width, height;
} sheets[] = {{"A4", 59528, 84188},       {"A3", 84188, 119055},
              {"A5", 41953, 59528},       {"B4 (JIS)", 72850, 103181},
              {"B5 (JIS)", 51591, 72850}, {"Letter", 62208, 80496},
              {"Legal", 62208, 102816},   {"사용자 정의", 0, 0}};
static constexpr int customSheet = sizeof(sheets) / sizeof(SheetSize) - 1;

static BRect SheetRect(float l, float t, float r, float b) {
  return ScaledRect(PanelScale(666, 475), l, t, r, b);
}
class SheetDiagram : public BView {
public:
  PaperValues values{};
  bool valid = false;
  SheetDiagram()
      : BView(SheetRect(367, 46, 644, 333), "인쇄 영역", B_FOLLOW_NONE,
              B_WILL_DRAW) {
    SetViewColor(228, 235, 244);
  }
  void Draw(BRect) override {
    if (!valid)
      return;
    const auto &v = values;
    float scale = std::min((Bounds().Width() - 38) / v[0], (Bounds().Height() - 38) / v[1]);
    float w = roundf(v[0] * scale), h = roundf(v[1] * scale);
    BRect page(0, 0, w, h);
    page.OffsetTo(roundf((Bounds().Width() - w) / 2),
                  roundf((Bounds().Height() - h) / 2));
    SetHighColor(196, 206, 221);
    FillRect(page.OffsetByCopy(3, 4));
    SetHighColor(255, 255, 255);
    FillRect(page);
    SetHighColor(139, 155, 179);
    StrokeRect(page);
    float x = page.left + (v[2] + v[8]) * scale,
          y = page.top + (v[4] + v[6]) * scale;
    BRect body(x, y, page.right - v[3] * scale,
               page.bottom - (v[5] + v[7]) * scale);
    if (v[8]) {
      SetHighColor(241, 187, 97);
      FillRect(BRect(page.left + 1, page.top + 1, page.left + v[8] * scale,
                     page.bottom - 1));
    }
    SetHighColor(188, 206, 231);
    if (v[6])
      StrokeLine(BPoint(x, page.top + v[4] * scale),
                 BPoint(body.right, page.top + v[4] * scale), B_MIXED_COLORS);
    if (v[7])
      StrokeLine(BPoint(x, page.bottom - v[5] * scale),
                 BPoint(body.right, page.bottom - v[5] * scale),
                 B_MIXED_COLORS);
    SetHighColor(232, 242, 255);
    FillRect(body);
    SetHighColor(60, 122, 213);
    StrokeRect(body);
    SetHighColor(155, 185, 226);
    if (body.Width() > 14)
      for (float line = y + 7; line < body.bottom - 4; line += 6)
        StrokeLine(BPoint(x + 5, line), BPoint(body.right - 5, line));
  }
};

class PageSetup : public BWindow {
  BMessenger target;
  PaperValues original, values;
  BView *panel;
  BTextControl *inputs[9];
  BMenuField *preset, *binding, *scope;
  BRadioButton *portrait, *landscape;
  SheetDiagram *diagram;
  BStringView *bodySize, *warning;
  BButton *apply;
  bool updating = false;
  static string Mm(uint32_t n) {
    char s[32];
    snprintf(s, sizeof s, "%.2f", n / unitsPerMM);
    string result = s;
    while (result.back() == '0')
      result.pop_back();
    if (result.back() == '.')
      result.pop_back();
    return result;
  }
  BStringView *Text(float x, float y, float w, const char *title,
                    bool bold = false) {
    auto t = new BStringView(SheetRect(x, y, x + w, y + 23), title, title);
    panel->AddChild(t);
    t->SetHighColor(41, 61, 86);
    if (bold)
      t->SetFont(be_bold_font);
    return t;
  }
  BMenuField *Menu(float x, float y, float width, const char *label,
                   float divider, uint32 command, vector<string> names) {
    auto menu = new BPopUpMenu(label);
    for (size_t i = 0; i < names.size(); ++i) {
      auto m = new BMessage(command);
      m->AddInt32("choice", i);
      menu->AddItem(new BMenuItem(names[i].c_str(), m));
    }
    auto f = new BMenuField(SheetRect(x, y, x + width, y + 28), label, label, menu,
                            true);
    f->SetDivider(divider * PanelScale(666, 475));
    panel->AddChild(f);
    menu->SetTargetForItems(this);
    menu->ItemAt(0)->SetMarked(true);
    return f;
  }
  void Field(int i, const char *label, float x, float y) {
    auto f = new BTextControl(SheetRect(x, y, x + 145, y + 27), label, label, "",
                              new BMessage('metr'));
    f->SetDivider(60 * PanelScale(666, 475));
    f->SetAlignment(B_ALIGN_LEFT, B_ALIGN_RIGHT);
    f->SetModificationMessage(new BMessage('metr'));
    panel->AddChild(f);
    inputs[i] = f;
  }
  void ShowValues() {
    updating = true;
    for (int i = 0; i < 9; ++i) {
      auto str = Mm(values[i]);
      if (str != inputs[i]->Text())
        inputs[i]->SetText(str.c_str());
    }
    binding->Menu()->ItemAt(values[10])->SetMarked(true);
    updating = false;
    Update();
  }
  void Update() {
    if (updating)
      return;
    bool numeric = true;
    for (int i = 0; i < 9; ++i) {
      const char *text = inputs[i]->Text();
      if (Mm(values[i]) == text)
        continue;
      char *end;
      double number = strtod(text, &end);
      if (text == end || *end || !std::isfinite(number) || number < 0 ||
          number * unitsPerMM > 2000000) {
        numeric = false;
        continue;
      }
      values[i] = std::lround(number * unitsPerMM);
    }
    const auto &v = values;
    if (v[0] != v[1])
      values[9] = v[0] > v[1];
    (v[9] ? landscape : portrait)->SetValue(B_CONTROL_ON);
    int match = customSheet;
    for (int i = 0; i < customSheet; i++) {
      if (std::abs(int(v[v[9]]) - int(sheets[i].width)) <= 3 &&
          std::abs(int(v[1 - v[9]]) - int(sheets[i].height)) <= 3) {
        match = i;
        break;
      }
    }
    preset->Menu()->ItemAt(match)->SetMarked(true);
    int w = int(v[0]) - int(v[2] + v[3] + v[8]),
        h = int(v[1]) - int(v[4] + v[5] + v[6] + v[7]);
    const char *error = nullptr;
    if (!numeric)
      error = "용지와 여백에 0 이상의 숫자를 입력하세요.";
    else if (w < 2835 || h < 2835)
      error = "본문의 폭과 높이가 각각 10 mm 이상이어야 합니다.";
    else if (uint64((v[0] + 49) / 50) * ((v[1] + 49) / 50) > 32000000)
      error = "용지가 화면 렌더링 한도를 초과합니다.";
    warning->SetText(error ? error : "");
    diagram->values = v;
    diagram->valid = !error;
    diagram->Invalidate();
    string info = error ? "" : ("본문   " + Mm(w) + " × " + Mm(h) + " mm");
    bodySize->SetText(info.c_str());
    apply->SetEnabled(!error);
  }

public:
  PageSetup(BWindow *parent, PaperValues initial, int section, int count)
      : BWindow(SheetRect(0, 0, 666, 475), "편집 용지 — RenkuHWP",
                B_TITLED_WINDOW_LOOK, B_MODAL_SUBSET_WINDOW_FEEL,
                B_NOT_RESIZABLE | B_NOT_ZOOMABLE | B_CLOSE_ON_ESCAPE),
        target(parent), original(initial), values(initial) {
    AddToSubset(parent);
    BRect frame = parent->Frame();
    MoveTo(frame.left + (frame.Width() - Bounds().Width()) / 2,
           frame.top + (frame.Height() - Bounds().Height()) / 2);
    MoveOnScreen();
    panel = new BView(Bounds(), "편집 용지", B_FOLLOW_ALL, B_WILL_DRAW);
    panel->SetViewColor(247, 249, 253);
    AddChild(panel);
    Text(22, 12, 250, "용지 설정   (mm)", true);
    vector<string> names;
    for (auto s : sheets)
      names.push_back(s.name);
    preset = Menu(22, 45, 312, "종류", 60, 'size', names);
    Field(0, "폭", 22, 83);
    Field(1, "높이", 189, 83);
    Text(22, 121, 55, "방향");
    portrait = new BRadioButton(SheetRect(86, 119, 165, 145), "세로", "세로",
                                new BMessage('port'));
    landscape = new BRadioButton(SheetRect(190, 119, 269, 145), "가로", "가로",
                                 new BMessage('land'));
    panel->AddChild(portrait);
    panel->AddChild(landscape);
    binding = Menu(22, 155, 312, "제본", 60, 'bind', {"한쪽", "맞쪽", "위로"});
    Text(22, 197, 165, "용지 여백   (mm)", true);
    auto resetMargins = new BButton(SheetRect(218, 195, 334, 222), "기본 여백",
                                    "기본 여백", new BMessage('marg'));
    panel->AddChild(resetMargins);
    Field(2, "왼쪽", 22, 232);
    Field(3, "오른쪽", 189, 232);
    Field(4, "위쪽", 22, 269);
    Field(5, "아래쪽", 189, 269);
    Field(6, "머리말", 22, 306);
    Field(7, "꼬리말", 189, 306);
    Field(8, "제본", 22, 343);
    Text(367, 12, 266, "본문 영역", true);
    diagram = new SheetDiagram();
    panel->AddChild(diagram);
    bodySize = Text(367, 343, 277, "");
    bodySize->SetAlignment(B_ALIGN_CENTER);
    string current = "현재 구역 (" + std::to_string(section + 1) + " / " +
                     std::to_string(count) + ")";
    scope = Menu(22, 385, 312, "적용 범위", 85, 'scop', {current, "문서 전체"});
    warning = Text(22, 429, 362, "");
    warning->SetHighColor(184, 57, 40);
    panel->AddChild(new BButton(SheetRect(387, 424, 467, 455), "원래대로",
                                "원래대로", new BMessage('orig')));
    panel->AddChild(new BButton(SheetRect(477, 424, 555, 455), "취소", "취소",
                                new BMessage(B_QUIT_REQUESTED)));
    apply = new BButton(SheetRect(565, 424, 644, 455), "적용", "적용",
                        new BMessage('okay'));
    panel->AddChild(apply);
    ShowValues();
  }
  void MessageReceived(BMessage *m) override {
    int32 choice = 0;
    m->FindInt32("choice", &choice);
    switch (m->what) {
    case 'metr':
      Update();
      break;
    case 'scop':
      break;
    case 'orig':
      values = original;
      scope->Menu()->ItemAt(0)->SetMarked(true);
      ShowValues();
      break;
    case 'marg': {
      const uint32_t defaults[] = {8504, 8504, 5669, 4252, 4252, 4252, 0};
      std::copy(defaults, defaults + 7, values.begin() + 2);
      ShowValues();
      break;
    }
    case 'bind':
      values[10] = choice;
      Update();
      break;
    case 'size':
      if (choice < 0 || choice >= customSheet) {
        inputs[0]->MakeFocus();
        inputs[0]->TextView()->SelectAll();
        break;
      }
      values[values[9]] = sheets[choice].width;
      values[1 - values[9]] = sheets[choice].height;
      ShowValues();
      break;
    case 'port':
    case 'land': {
      uint32_t next = m->what == 'land';
      if (next != values[9]) {
        std::swap(values[0], values[1]);
        values[9] = next;
      }
      ShowValues();
      break;
    }
    case 'okay': {
      Update();
      if (!apply->IsEnabled())
        break;
      bool all = scope->Menu()->ItemAt(1)->IsMarked();
      if (values != original || all) {
        BMessage out('papp');
        out.AddBool("all", all);
        out.AddData("paper", B_RAW_TYPE, values.data(), sizeof(values));
        target.SendMessage(&out);
      }
      PostMessage(B_QUIT_REQUESTED);
      break;
    }
    default:
      BWindow::MessageReceived(m);
    }
  }
};
