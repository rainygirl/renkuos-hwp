enum {
  EqualW = 'eqwd',
  EqualH = 'eqht',
  BlockSum = 'bsum',
  BlockMean = 'bavg',
  BlockProduct = 'bprd',
  BlockClear = 'bclr',
  AllCells = 'acel',
  RowCells = 'rcel',
  ColCells = 'ccel',
  MergeCells = 'mcel',
  UnmergeCells = 'ucel',
  SplitCells = 'scel',
  Apply = 'oapp',
  Choose = 'opic',
  Picked = 'ofil',
  Remove = 'odel',
  AddRow = 'orow',
  AddCol = 'ocol',
  DropRow = 'drow',
  DropCol = 'dcol',
  EditObjects = 'objs',
  SetObject = 'oset',
  NewTable = 'ntab',
  NewEquation = 'nequ',
  NewPicture = 'npic',
  PageBack = 'pgbk',
  PageNext = 'pgnx',
  PageZoom = 'zoom',
  Print = 'prnt',
  Export = 'expd',
  WritePDF = 'wpdf',
  SelectPoint = 'slpt',
  UndoObject = 'oudo'
};

// The script is a child of the page. Its position follows the typeset result.
class FormulaInput : public InputView {
public:
  bool part = false;
  FormulaInput(const string &text)
      : InputView(BRect(0, 0, 359, 28), "수식 입력", BRect(6, 4, 353, 27),
                  B_FOLLOW_NONE) {
    SetWordWrap(false);
    SetFontAndColor(be_fixed_font);
    SetMaxBytes(16384);
    SetDoesUndo(true);
    SetViewColor(235, 245, 255);
    SetText(text.c_str());
    SelectAll();
  }
  void KeyDown(const char *keys, int32 count) override {
    if (part && count == 1 && keys[0] == B_TAB) {
      Window()->PostMessage('opab');
      return;
    }
    if (count == 1 && (keys[0] == B_ESCAPE || keys[0] == B_ENTER)) {
      Window()->PostMessage(keys[0] == B_ESCAPE ? 'oesc' : 'oend');
      return;
    }
    InputView::KeyDown(keys, count);
  }
};

class ObjectTools : public BView {
  float x = 12;
  float rowScale;
  void Tool(int icon, uint32 action, const char *name) {
    AddChild(new ToolButton(RowRect(rowScale, x, 2, x + 36, 36), icon, name, action, name));
    x += 40;
  }
  void Label(const char *text, float width) {
    auto label = new BStringView(RowRect(rowScale, x, 4, x + width - 3, 34), text, text);
    label->SetFontSize(12 * rowScale);
    label->SetViewColor(ViewColor());
    AddChild(label);
    x += width;
  }
  BTextControl *Number(const char *name, double value) {
    Label(name, 74);
    char s[32];
    snprintf(s, sizeof s, "%.5g", value);
    auto t = new BTextControl(RowRect(rowScale, x, 6, x + 77, 34), name, "", s,
                              new BMessage(Apply));
    t->SetDivider(0);
    AddChild(t);
    x += 89;
    return t;
  }

public:
  float RowScale() const { return rowScale; }
  BStringView *hint = nullptr;
  BTextControl *width = nullptr, *height = nullptr;
  BTextControl *rows = nullptr, *cols = nullptr;
  BTextControl *Count(const char *name, const char *value) {
    Label(name, 26);
    auto t = new BTextControl(RowRect(rowScale, x, 6, x + 45, 34), name, "", value,
                              new BMessage(SplitCells));
    t->SetDivider(0);
    t->SetToolTip("셀 나누기  ·  줄과 칸 수를 입력한 뒤 Enter");
    AddChild(t);
    x += 54;
    return t;
  }
  ObjectTools(BRect frame, Action a)
      : BView(frame, "개체 도구", B_FOLLOW_LEFT_RIGHT | B_FOLLOW_TOP,
              B_WILL_DRAW) {
    SetViewColor(247, 249, 253);
    rowScale = std::min(UiScale(), frame.Width() / 1010.f);
    if (a.kind == 66) {
      Label((std::to_string(a.a) + "개 선택").c_str(), 88);
      Tool(TrashIcon, Remove, "선택한 개체 삭제");
      Tool(FinishIcon, 'oend', "선택 해제");
      Label("Shift+클릭  선택 전환     드래그  본문으로 이동     Esc  해제", 460);
      return;
    }
    if (a.kind == 4) {
      Label("표", 36);
      Tool(RowPlus, AddRow, "아래에 행 추가");
      Tool(RowMinus, DropRow, "현재 행 삭제");
      Tool(ColumnPlus, AddCol, "오른쪽에 열 추가");
      Tool(ColumnMinus, DropCol, "현재 열 삭제");
      x += 10;
      Tool(MergeIcon, MergeCells, "선택한 셀 합치기");
      Tool(UnmergeIcon, UnmergeCells, "합친 셀 원래 격자로 나누기");
      x += 10;
      rows = Count("줄", "1");
      cols = Count("칸", "2");
      Tool(SplitIcon, SplitCells, "지정한 줄과 칸으로 각 셀 나누기");
      x += 8;
      Tool(EvenWidth, EqualW, "셀 너비를 같게 (W)");
      Tool(EvenHeight, EqualH, "셀 높이를 같게 (H)");
      Tool(SumIcon, BlockSum, "블록 합계 · 맨 끝 셀에 결과 입력");
      x += 8;
      Tool(20, PageBack, "이전 쪽 (셀 선택 유지)");
      Tool(21, PageNext, "다음 쪽 (셀 선택 유지)");
      Tool(22, PageZoom, "한 쪽 맞춤 / 150%");
    } else if (a.kind == 6) {
      Label("그림", 52);
      Tool(PictureIcon, Choose, "그림 바꾸기");
      x += 10;
      width = Number("폭 (mm)", a.a * 25.4 / 7200);
      height = Number("높이 (mm)", a.b * 25.4 / 7200);
      Tool(ResizeIcon, Apply, "크기 적용");
    } else {
      Label("수식", 52);
      width = Number("크기 (pt)", a.a / 100.);
      Tool(12, Smaller, "수식 작게");
      Tool(13, Bigger, "수식 크게");
      Tool(16, 'oful', "수식 전체 편집");
      Tool(CancelIcon, 'oesc', "수식 편집 취소 (Esc)");
    }
    x += 12;
    if (a.kind != 5)
      Tool(TrashIcon, Remove,
           a.kind == 4   ? "표 전체 삭제"
           : a.kind == 6 ? "그림 삭제"
                         : "수식 삭제");
    Tool(FinishIcon, 'oend', "본문으로 돌아가기");
    x += 20;
    if (a.kind == 5 || a.kind == 15) {
      hint = new BStringView(RowRect(rowScale, x, 4, x + 460, 34), "수식 안내",
                             "수식 요소 클릭     Enter  적용     Esc  취소");
      hint->SetViewColor(ViewColor());
      AddChild(hint);
      return;
    }
    if (a.kind == 4) {
      Label("F5  블록   ·   Shift+클릭  확장", 210);
      return;
    }
    Label(a.kind == 4 ? "드래그·F5  셀 블록     방향키  범위 조절     Esc  해제"
          : a.kind == 6
              ? "모서리  비율 유지     변  폭·높이 조절     안쪽  본문으로 이동"
              : "지면에서 수식 입력     Enter  적용     Esc  취소",
          420);
  }
};
