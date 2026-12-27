#pragma once

// The order matches the 24 x 24 cells of toolbar.svg.
struct Tool {
  uint32 action;
  const char *title, *hint;
  bool divider = false;
  int icon = -1;
};
static constexpr Tool tools[] = {
    {NewDoc, "새 문서", "새 문서  (Alt+N)"},
    {OpenDoc, "열기", "열기  (Alt+O)"},
    {SaveDoc, "저장", "저장  (Alt+S)"},
    {'pgdf', "용지", "편집 용지 설정 (Alt+Shift+L)"},
    {Print, "인쇄", "인쇄  (Alt+P)"},
    {Export, "PDF", "PDF로 내보내기  (Alt+Shift+P)"},
    {B_UNDO, "취소", "실행 취소 / 다시 실행  (Alt+Z)", true},
    {B_CUT, "오리기", "잘라내기  (Alt+X)"},
    {B_COPY, "복사", "복사  (Alt+C)"},
    {B_PASTE, "붙이기", "붙여넣기  (Alt+V)"},
    {Bold, "굵게", "굵게  (Alt+B)", true},
    {Italic, "기울임", "기울임  (Alt+I)"},
    {Smaller, "작게", "글자 작게"},
    {Bigger, "크게", "글자 크게"},
    {NewTable, "표", "표 넣기 (2×2)  ·  셀에서 행과 열 조절", true},
    {NewPicture, "그림", "그림 넣기"},
    {NewEquation, "수식", "수식 넣기"},
    {EditObjects, "개체", "현재 쪽의 첫 개체 선택  (Alt+E)"},
    {'head', "머리말", "머리말 편집  (Alt+Shift+H)", true, HeaderIcon},
    {'foot', "꼬리말", "꼬리말 편집  (Alt+Shift+F)", false, FooterIcon},
    {'pnum', "쪽 번호", "쪽 번호 매기기  (Alt+Shift+N)", false, NumberIcon},
    {Prev, "앞 구역", "이전 구역", true},
    {Next, "뒤 구역", "다음 구역"},
    {PageBack, "이전 쪽", "이전 쪽", true},
    {PageNext, "다음 쪽", "다음 쪽"},
    {PageZoom, "쪽 맞춤", "한 쪽 맞춤 / 150% 확대"}};

class Toolbar : public BView {
  static constexpr int count = sizeof tools / sizeof(Tool);

  ToolButton *buttons[count];
  void Arrange() {
    float width = (Bounds().Width() - Ui(70)) / count;
    float x = Ui(8);
    for (int i = 0; i < count; ++i) {
      if (tools[i].divider)
        x += Ui(9);
      buttons[i]->MoveTo(roundf(x), Ui(3));
      buttons[i]->ResizeTo(roundf(x + width) - roundf(x) - 2, Ui(36) - 1);
      x += width;
    }
  }

public:
  Toolbar(float right)
      : BView(BRect(0, 0, right, Ui(42) - 1), "tools",
              B_FOLLOW_LEFT_RIGHT | B_FOLLOW_TOP,
              B_WILL_DRAW | B_FRAME_EVENTS | B_FULL_UPDATE_ON_RESIZE) {
    SetViewColor(247, 249, 253);
    for (int i = 0; i < count; i++) {
      auto &t = tools[i];
      int icon = t.icon >= 0 ? t.icon : (i >= 21 ? i - 3 : i);
      buttons[i] =
          new ToolButton(BRect(0, 0, 34, 35), icon, t.title, t.action, t.hint);
      AddChild(buttons[i]);
    }
    Arrange();
  }
  BButton *Find(uint32 action) {
    for (int i = 0; i < count; i++)
      if (tools[i].action == action)
        return buttons[i];
    return nullptr;
  }
  void FrameResized(float, float) override { Arrange(); }
  void Draw(BRect) override {
    SetHighColor(209, 219, 232);
    for (int i = 0; i < count; i++)
      if (tools[i].divider) {
        float x = buttons[i]->Frame().left - Ui(5);
        StrokeLine(BPoint(x, Ui(11)), BPoint(x, Ui(32)));
      }
    StrokeLine(Bounds().LeftBottom(), Bounds().RightBottom());
  }
};
