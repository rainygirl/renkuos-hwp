#pragma once
class QuickBar : public BView {
  float x = 12;
  float rowScale;
  void Button(int icon, uint32 action, const char *name) {
    AddChild(new ToolButton(RowRect(rowScale, x, 2, x + 36, 36), icon, name, action, name));
    x += 40;
  }
  BTextControl *Field(const char *label, float width, float divider) {
    auto input =
        new BTextControl(RowRect(rowScale, x, 5, x + width, 34), label, label, "", nullptr);
    input->SetDivider(std::min(Ui(divider), width * rowScale - Ui(40)));
    AddChild(input);
    x += width + 12;
    return input;
  }

public:
  uint32 kind;
  BTextControl *query, *replacement = nullptr;
  BStringView *status;
  BMenuField *options = nullptr;
  bool ignoreCase = false, wholeWord = false;
  int mode = 0;
  string SearchPrefix() const {
    static const char *prefix[] = {"", "(?s)", "(?g)", "(?m)", "(?h)", "(?j)", "(?r)"};
    return string(ignoreCase ? "(?i)" : "") + (wholeWord ? "(?w)" : "") + prefix[mode];
  }
  void SetOptions(int option) {
    if (!options) return;
    if (option == 7) ignoreCase = !ignoreCase;
    else if (option == 8) wholeWord = !wholeWord;
    else if (option >= 0 && option <= 6) mode = option;
    auto menu = options->Menu();
    for (int i = 0; i < 9; ++i)
      menu->ItemAt(i)->SetMarked(i == 7 ? ignoreCase : i == 8 ? wholeWord : i == mode);
    options->MenuItem()->SetLabel(menu->ItemAt(mode)->Label());
    const char *hints[] = {"문단은 \\n, 탭은 \\t","가로 공백 무시","? 한 글자, * 여러 글자",
                          "쉼표 또는 쌍반점으로 구분","한글 독음으로 검색","초성·중성 또는 ~종성","정규식 · 바꿀 내용에 $1, $2"};
    status->SetText(hints[mode]);
    query->MakeFocus();
  }
  QuickBar(BRect frame, uint32 op, const char *label)
      : BView(frame, "command", B_FOLLOW_LEFT_RIGHT | B_FOLLOW_TOP,
              B_WILL_DRAW),
        kind(op) {
    rowScale = std::min(UiScale(), frame.Width() / 1010.f);
    SetViewColor(247, 249, 253);
    if (kind == 120 || kind == 121) {
      query = Field(label, 283, 82);
      query->TextView()->HideTyping(true);
      if (kind == 121) {
        replacement = Field("암호 확인", 283, 82);
        replacement->TextView()->HideTyping(true);
      }
      Button(FinishIcon, 'qrun', "확인");
    } else if (kind == 54 || kind == 103) {
      if (kind == 103) {
        auto menu = new BPopUpMenu("찾기 조건",false,false);
        int index = 0;
        for (const char *title : {"일반 찾기","띄어쓰기 무시","아무개 문자","여러 단어",
                                   "한글로 한자 찾기","자소 단위","조건식","대소문자 무시","온전한 낱말"}) {
          auto message = new BMessage('fopt');
          message->AddInt32("condition",index++);
          menu->AddItem(new BMenuItem(title,message));
        }
        options = new BMenuField(RowRect(rowScale, x,5,x+148,34),"options",nullptr,menu,true);
        options->SetDivider(0);
        AddChild(options);
        x += 156;
      }
      query = Field(label, kind == 103 ? 205 : 252, 75);
      replacement = Field("바꿀 내용", kind == 103 ? 205 : 252, 75);
      Button(20, 'qprv', "이전 찾기");
      Button(FindIcon, 'qrun', "다음 찾기");
      Button(ReplaceIcon, 'qone', "현재 항목 바꾸기");
      Button(ReplaceAllIcon, 'qall', kind == 103 ? "문서 전체 바꾸기" : "현재 구역 모두 바꾸기");
    } else if (kind == 81) {
      query = Field(label, 482, 132);
      Button(20, 'qprv', "이전 차트");
      Button(21, 'qnxt', "다음 차트");
      Button(FinishIcon, 'qrun', "적용");
    } else if (kind == 101 || kind == 104) {
      query = Field(label, 365, 98);
      Button(20, 'qprv', "이전");
      Button(21, kind == 101 ? 'qnxt' : 'qrun', "다음");
      if (kind == 101)
        Button(FinishIcon, 'qrun', "적용");
    } else {
      query = Field(label, 582, 139);
      Button(FinishIcon, 'qrun', "적용");
    }
    Button(CancelIcon, 'qend', "닫기");
    status =
        new BStringView(RowRect(rowScale, x + 6, 4, Bounds().right / rowScale - 8, 34), "result", "");
    status->SetViewColor(ViewColor());
    AddChild(status);
  }
};
