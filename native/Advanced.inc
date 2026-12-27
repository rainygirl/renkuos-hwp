// Included inside Editor. Undo and review operate on the same validated
// document snapshots so that a text change and its dependent formulas move
// together.
InnerView *inner = nullptr;
bool FinishInner(bool cancel = false) {
  if (!inner)
    return true;
  string text = inner->Text();
  if (!cancel && text != inner->previous) {
    Action cmd;
    cmd.kind = 99;
    if (!ChangeObject(cmd, inner->prefix + text)) {
      inner->MakeFocus();
      return false;
    }
  }
  inner->RemoveSelf();
  delete inner;
  inner = nullptr;
  paper->MakeFocus();
  page->Invalidate();
  return true;
}
void EditInner(BMessage *m) {
  BRect frame;
  const char *label;
  if (!FinishInner() || !FinishBand() || (!cell && !FinishObject()) ||
      m->FindRect("frame", &frame) != B_OK ||
      m->FindString("label", &label) != B_OK)
    return;
  CloseQuick();
  ClearBlock();
  string value = label;
  size_t split = value.find('|');
  if (split == string::npos || frame.Width() < 12 || frame.Height() < 8)
    return;
  frame.InsetBy(1, 1);
  inner =
      new InnerView(frame, value.substr(0, split + 1), value.substr(split + 1));
  page->AddChild(inner);
  inner->MakeFocus();
  inner->SelectAll();
  pageStatus->SetText("안쪽 셀   ·   Shift+Enter 줄 바꿈   ·   Enter 적용   ·   Esc 취소");
}
void Sketch(BMessage *m) {
  int32 w, h, x, y;
  if (m->FindInt32("w", &w) != B_OK || m->FindInt32("h", &h) != B_OK ||
      m->FindInt32("x", &x) != B_OK || m->FindInt32("y", &y) != B_OK)
    return;
  const char *curve=nullptr;
  m->FindString("curve",&curve);
  if ((!curve && (w < 1200 || h < 450)) || !FinishObject())
    return;
  Job hit(source, section);
  Prepare(hit, 24);
  hit.op.a = page->index;
  hit.op.para = x;
  hit.op.index = y;
  if (!hit.Execute() || hit.styles.empty() || hit.styles[0].size != 0) {
    pageStatus->SetText("그릴 본문 위치를 선택하세요.");
    return;
  }
  Action a;
  if (curve) {
    a.kind=86;
    a.a=a.b=hit.styles[0].offset;
    a.para=w; a.index=h;
    ChangeObject(a,curve);
    return;
  }
  a.kind = 109;
  a.para = hit.styles[0].offset;
  a.index = w;
  a.cell = h;
  a.a = std::clamp<int32>((h + 1000) / 2000, 1, 30);
  a.b = std::clamp<int32>((w + 2800) / 5600, 1, 16);
  ChangeObject(a);
}

struct Version {
  string bytes;
  int section;
  int32 caret;
};
vector<Version> past, future;
bigtime_t checkpointDue = 0;
bool tracking = false, haveBaseline = false;
Version baseline;
string reviewAuthor = "RenkuHWP", reviewSource;
void DecideAuthor(uint32 id) {
  string prompt = "작성자 [" + std::to_string(id) + "]의 변경을 처리합니다. 이전 단계별 실행 취소 내역이 초기화됩니다.";
  int answer = (new BAlert("RenkuHWP", prompt.c_str(), "취소", "거부", "수락"))->Go();
  if (answer < 1) return;
  Job choice(reviewSource, 0);
  choice.op.kind = 151;
  choice.op.a = id;
  choice.op.b = answer == 2;
  if (!choice.Execute()) { Alert(choice.output); return; }
  Job project(choice.output, 0);
  project.op.kind = 122;
  if (!project.Execute()) { Alert(project.output); return; }
  bool complete = project.output.empty();
  if (!Restore({complete ? choice.output : project.output, 0, 0})) return;
  past.clear(); future.clear();
  reviewSource = complete ? string{} : std::move(choice.output);
  baseline = {project.items.empty() ? source : project.items.front().label, 0, 0};
  if (!complete) Push(past, baseline);
  reviewDirty = true;
  Refresh();
}
BMenuItem *trackingMenu = nullptr;
BFilePanel *comparePanel = nullptr;
Action brush;
string copiedRange;
bool haveBrush = false;
vector<Entry> candidates;
size_t candidate = 0;
int32 choiceStart = 0, choiceEnd = 0;
string quickPrefix;

Version Current(const string &bytes) {
  int32 a, b;
  paper->GetSelection(&a, &b);
  return {bytes, section, cell ? bodyPos : a};
}
static void Push(vector<Version> &list, Version item) {
  if (!list.empty() && list.back().bytes == item.bytes)
    return;
  size_t used = item.bytes.size();
  for (auto &v : list)
    used += v.bytes.size();
  while (!list.empty() && (list.size() >= 40 || used > 96 * 1024 * 1024)) {
    used -= list.front().bytes.size();
    list.erase(list.begin());
  }
  list.push_back(std::move(item));
}
void Remember(const string &bytes) {
  Push(past, Current(bytes));
  future.clear();
  checkpointDue = 0;
}
bool CommitText() {
  checkpointDue = 0;
  if (!paper->dirty)
    return true;
  string bytes;
  if (!Snapshot(bytes, true))
    return false;
  if (bytes != source) {
    Remember(source);
    source.swap(bytes);
    objectDirty = source != original;
  }
  paper->dirty = false;
  paper->edits.clear();
  return true;
}
bool Restore(const Version &v) {
  Job j(v.bytes, v.section);
  if (!j.Execute()) {
    Alert(j.output);
    return false;
  }
  CloseQuick();
  CloseTools();
  source = v.bytes;
  section = v.section;
  total = abs(j.sections);
  objects = j.sections < 0;
  paper->inCell = false;
  cell = anchor = 0;
  objectDirty = source != original;
  paper->Apply(j);
  auto pos = std::clamp<int32>(v.caret, 0, paper->TextLength());
  paper->Select(pos, pos);
  checkpointDue = 0;
  Refresh();
  DisplayPage(page->index, true);
  return true;
}
void History(bool redo) {
  if (!FinishBand() || (!cell && !FinishObject()))
    return;
  if (!CommitText()) {
    if (!redo && paper->dirty) {
      BMessage cancel(B_UNDO);
      paper->MessageReceived(&cancel);
    }
    return;
  }
  auto &from = redo ? future : past;
  if (from.empty()) {
    pageStatus->SetText(redo ? "다시 실행할 작업이 없습니다."
                             : "취소할 작업이 없습니다.");
    return;
  }
  auto old = Current(source);
  if (Restore(from.back())) {
    from.pop_back();
    Push(redo ? past : future, std::move(old));
  }
}
bool Jump(int s) {
  if (s == section)
    return true;
  if (s < 0 || s >= total || !CommitText())
    return false;
  Job j(source, s);
  if (!j.Execute()) {
    Alert(j.output);
    return false;
  }
  CloseTools();
  section = s;
  cell = anchor = 0;
  paper->inCell = false;
  paper->Apply(j);
  objects = j.sections < 0;
  Refresh();
  DisplayPage(0, true);
  return true;
}
bool Inspect(Action a, const string &value, vector<Entry> &out) {
  string bytes;
  if (!Snapshot(bytes, true))
    return false;
  Job j(a.kind == 108 && !reviewSource.empty() && !Dirty() ? reviewSource : bytes, section);
  j.op = a;
  j.op.value = value.data();
  j.op.len = value.size();
  if (!j.Execute()) {
    Alert(j.output);
    return false;
  }
  out = std::move(j.items);
  return true;
}
void Report(uint32 kind, const string &data) {
  Action a;
  a.kind = kind;
  vector<Entry> items;
  if (!Inspect(a, data, items))
    return;
  if (items.empty()) {
    Alert(kind == 105 ? "본문과 표·개체 목록이 같습니다."
                      : "교정 부호와 메모가 없습니다.");
    return;
  }
  for (size_t n = 0; n < items.size();) {
    string lines = kind == 105 ? "비교 문서 → 현재 문서\n\n" : "교정 부호·메모\n\n";
    for (int k = 0; k < 7 && n < items.size(); ++n, ++k)
      lines += items[n].label + "\n";
    if (n == items.size()) {
      Alert(lines);
      return;
    }
    if ((new BAlert("RenkuHWP", lines.c_str(), "닫기", "다음", nullptr,
                    B_WIDTH_AS_USUAL, B_INFO_ALERT))
            ->Go() != 1)
      return;
  }
}
void Review(uint32 mode) {
  CloseQuick();
  if (!FinishBand() || !FinishObject() || !CommitText())
    return;
  if (mode == 'rvan') {
    if (tracking && source != original && baseline.bytes != source) {
      Alert("작성자를 바꾸기 전에 현재 변경을 저장하세요.");
      return;
    }
    OpenQuick(150, "변경 작성자");
    if (quick) {
      quick->query->SetText(reviewAuthor.c_str());
      quick->query->TextView()->SelectAll();
    }
    return;
  }
  if (mode == 'rval') {
    Job list(reviewSource, 0);
    list.op.kind = 150;
    if (!list.Execute()) { Alert(list.output); return; }
    vector<size_t> pages{0};
    int lines = 0;
    for (size_t i=0; i<list.output.size(); ++i) {
      if (list.output[i]=='\n' && ++lines==12 && i+1<list.output.size()) {
        pages.push_back(i+1);
        lines=0;
      }
    }
    for (size_t i=0; ; ) {
      const bool more = i+1 < pages.size();
      auto excerpt = list.output.substr(pages[i], (more ? pages[i+1] : list.output.size()) - pages[i]);
      if (pages.size()==1) { Alert(excerpt); break; }
      excerpt = "작성자별 변경 내역    " + std::to_string(i+1) + " / " + std::to_string(pages.size()) + "\n\n" + excerpt;
      auto box = new BAlert("RenkuHWP",excerpt.c_str(),"닫기",i ? "이전" : "다음",i && more ? "다음" : nullptr);
      int answer=box->Go();
      if (answer<=0) break;
      if (i && answer==1) --i;
      else if (more) ++i;
      else break;
    }
    return;
  }
  if (mode == 'rvad') {
    if (!tracking || reviewSource.empty() || Dirty() || source != original) {
      Alert("작성자별 처리는 변경을 저장한 HWP·HWPX에서 사용할 수 있습니다.");
      return;
    }
    OpenQuick(151, "작성자 번호");
    if (quick) quick->status->SetText("작성자별 내역에서 확인한 번호를 입력하세요.");
    return;
  }
  if (mode == 'rvon') {
    if (!tracking && (new BAlert("RenkuHWP", "추적 중 저장하면 삭제한 내용과 이전 원문이 파일에 포함됩니다. 배포 전에 변경을 모두 수락하고 추적을 종료하세요.", "취소", "추적 시작"))->Go() != 1)
      return;
    if (tracking && baseline.bytes != source) {
      int result =
          (new BAlert("RenkuHWP", "추적을 마치기 전에 변경 사항을 처리하세요.",
                      "취소", "모두 거부", "모두 수락", B_WIDTH_AS_USUAL,
                      B_WARNING_ALERT))
              ->Go();
      if (result < 1)
        return;
      if (result == 1) {
        auto old = Current(source);
        if (!Restore(baseline))
          return;
        Push(past, std::move(old));
        future.clear();
      }
    }
    if (tracking) {
      reviewSource.clear();
      haveBaseline = false;
      baseline = {};
    }

    reviewDirty = true;
    tracking = !tracking;
    if (tracking && !haveBaseline) {
      baseline = Current(source);
      haveBaseline = true;
    }
    trackingMenu->SetMarked(tracking);
    Refresh();
    return;
  }
  if (!haveBaseline) {
    Alert("변경 내용 추적을 먼저 켜세요.");
    return;
  }
  if (mode == 'rvbk') {
    if (source == baseline.bytes || past.empty()) {
      pageStatus->SetText("거부할 변경이 없습니다.");
      return;
    }
    History(false);
    return;
  }
  if (mode == 'rvls') {
    Report(105, baseline.bytes);
    return;
  }
  if (mode == 'rvno') {
    auto old = Current(source);
    if (!Restore(baseline))
      return;
    Push(past, std::move(old));
    future.clear();
  }
  reviewDirty = true;
  reviewSource.clear();
  baseline = tracking ? Current(source) : Version{};
  haveBaseline = tracking;
  Refresh();
  pageStatus->SetText(mode == 'rvno' ? "추적 시작 상태로 복원했습니다."
                                     : "변경 사항을 수락했습니다.");
}
void ToggleSpot(int target) {
  if (!cell || !target || page->CellRange(target).para < 0)
    return;
  if (page->spots.empty()) {
    page->spots.push_back(cell);
    page->block = page->CellRange(cell);
  }
  auto &list = page->spots;
  auto it = std::find(list.begin(), list.end(), target);
  if (it == list.end())
    list.push_back(target);
  else
    list.erase(it);
  if (list.empty()) {
    ClearBlock();
    return;
  }
  paper->cellBlock = true;
  paper->MakeEditable(false);
  page->Invalidate();
  ShowBlock();
}
bool ApplySpots(const string &style) {
  if (page->spots.empty())
    return false;
  Action a = selectedObject.op;
  a.kind = 82;
  string data;
  for (int id : page->spots) {
    auto grid = page->CellRange(id);
    if (grid.para != int(a.para) || grid.ctrl != int(a.index))
      return true;
    if (id < 0 || size_t(id) >= page->modelIds.size() || page->modelIds[id] < 0)
      return true;
    data += std::to_string(page->modelIds[id]) + " ";
  }
  a.cell = (a.a << 16) | a.b;
  ChangeObject(a, data + "|" + style);
  return true;
}
Action RangeCommand(uint32 kind) {
  auto a = selectedObject.op;
  auto b = page->block.para >= 0 ? page->block : page->CellRange(cell);
  a.kind = kind;
  a.a = b.top;
  a.b = b.left;
  a.cell = (uint32(b.bottom) << 16) | uint32(b.right);
  return a;
}
void CopyRich() {
  if (!cell || !page->spots.empty()) {
    Alert("한 표 안의 직사각형 블록을 선택하세요.");
    return;
  }
  if (!CommitText())
    return;
  auto a = RangeCommand(77);
  copiedRange = std::to_string(section) + " " + std::to_string(a.para) + " " +
                std::to_string(a.index) + " " + std::to_string(a.a) + " " +
                std::to_string(a.b) + " " + std::to_string(a.cell >> 16) + " " +
                std::to_string(a.cell & 65535);
  copiedSource = source;
  pageStatus->SetText(
      "셀 모양과 개체를 복사했습니다. 붙일 곳의 첫 셀을 선택하세요.");
}
string copiedSource;
void ReplaceSelection(const string &s, int32 l, int32 r) {
  if (l < 0 || r < l || r > paper->TextLength())
    return;
  if (l != r)
    paper->Delete(l, r);
  paper->Insert(l, s.data(), s.size());
  paper->Select(l, l + s.size());
  paper->MakeFocus();
}
void ChooseCandidate(int step) {
  if (candidates.empty())
    return;
  candidate = (candidate + candidates.size() + step) % candidates.size();
  quick->query->SetText(candidates[candidate].label.c_str());
  string info =
      std::to_string(candidate + 1) + " / " + std::to_string(candidates.size());
  quick->status->SetText(info.c_str());
}
void ExtraCommand(uint32 kind, string value) {
  int32 l, h;
  paper->GetSelection(&l, &h);
  Action a;
  a.kind = kind;
  a.a = l;
  a.b = h;
  if (kind >= 100 && kind <= 102) {
    a.cell = cell;
    if (kind != 102 && l == h) {
      Alert("변환할 단어나 글자를 선택하세요.");
      return;
    }
    if (kind == 100)
      a.a = value == "traditional";
    vector<Entry> hits;
    if (!Inspect(a, string(paper->Text() + l, h - l), hits) || hits.empty())
      return;
    if (kind == 102) {
      brush = hits[0].op;
      haveBrush = true;
      pageStatus->SetText("글자와 문단 모양을 복사했습니다.");
    } else if (kind == 100)
      ReplaceSelection(hits[0].label, l, h);
    else {
      choiceStart = l;
      choiceEnd = h;
      candidates = std::move(hits);
      candidate = 0;
      OpenQuick(101, "한자·독음");
      if (quick)
        ChooseCandidate(0);
    }
    return;
  }
  if (kind == 83) {
    if (!haveBrush) {
      Alert("먼저 모양을 복사하세요.");
      return;
    }
    a.para = brush.para;
    a.index = brush.index;
    a.cell = cell;
  } else if (kind == 86) {
    a.para = 11500;
    a.index = 5800;
  } else if ((kind >= 70 && kind <= 77) || kind == 79 || kind == 80 || kind == 204) {
    if (!cell) {
      Alert("표에서 셀을 선택하세요.");
      return;
    }
    if (kind == 77 &&
        (copiedRange.empty() || source != copiedSource || paper->dirty)) {
      Alert("현재 문서에서 셀을 다시 복사하세요.");
      return;
    }
    if (kind == 77)
      value = copiedRange;
    if (kind == 75 || kind == 76 || kind == 77 || kind == 80 || kind == 204)
      a = RangeCommand(kind);
    else {
      a = selectedObject.op;
      a.kind = kind;
    }
  }
  if (ChangeObject(a, value))
    CloseQuick();
}
void ChartEntry(int step) {
  Action read{};
  read.kind = 127;
  read.a = quickPrefix == "@labels " ? 1 : quickPrefix == "@names " ? 2 : (quickPrefix=="@matrix " || quickPrefix=="@transpose ") ? 3 : 0;
  vector<Entry> charts;
  if (!Inspect(read, "", charts) || charts.empty()) {
    CloseQuick();
    pageStatus->SetText("편집할 차트가 없습니다.");
    return;
  }
  int count = (int)charts.size();
  quick->mode = (quick->mode + count + step) % count;
  quick->query->SetText(charts[quick->mode].label.c_str());
  quick->query->TextView()->SelectAll();
  quick->status->SetText(read.a==3 ? (quickPrefix=="@transpose " ? "적용하면 행과 열 교환 · 표 연결 해제" : "항목|항목;계열|값|값 · 표 연결 해제") : read.a ? "이름은 | 로 구분 · 적용 시 표 연결 해제" : "적용 시 표 연결 해제");
}
void AdvancedMessage(BMessage *m) {
  int32 kind = 0;
  m->FindInt32("kind", &kind);
  const char *data = "", *label = "";
  m->FindString("value", &data);
  m->FindString("label", &label);
  CloseQuick();
  if (!FinishBand() || (!cell && !FinishObject()))
    return;
  if (kind == 206) {
    int32 start,end;
    paper->GetSelection(&start,&end);
    vector<Entry> report;
    Action a{};
    a.kind=206;
    if(Inspect(a,string(paper->Text()+start,end-start),report) && !report.empty())
      (new BAlert("문서 통계",report[0].label.c_str(),"확인",nullptr,nullptr,B_WIDTH_AS_USUAL,B_INFO_ALERT))->Go();
    return;
  }
  if (kind == 207) {
    if(paper->cellBlock){ Alert("셀 블록 안에서 글자를 선택하세요."); return; }
    int32 start,end;
    paper->GetSelection(&start,&end);
    Action op{};
    if(cell){op=selectedObject.op;op.cell++;}
    op.kind=207;op.a=start;op.b=end;
    ChangeObject(op,data);
    return;
  }
  if (kind == 153) {
    if (!FinishObject()) return;
    page->drawingTool=153;
    pageStatus->SetText("지면 위를 드래그해 자유곡선을 그리세요. Esc로 취소");
    return;
  }
  if (kind == 109) {
    if (!FinishObject())
      return;
    page->drawingTool = 109;
    pageStatus->SetText(
        "본문 위에서 사각형을 끌어 표 크기를 지정하세요. Esc로 종료");
    return;
  }
  if (kind == 110) {
    CopyRich();
    return;
  }
  if (kind == 111 || kind == 112) {
    if (!cell) {
      Alert("먼저 표 안의 셀을 선택하세요.");
      return;
    }
    page->drawingTool = kind;
    pageStatus->SetText(kind == 111
                            ? "셀을 가로 또는 세로로 그어 나눕니다. Esc로 종료"
                            : "지울 경계를 가로질러 끕니다. Esc로 종료");
    return;
  }
  if (kind == 113) {
    BEntry file("/boot/system/apps/CharacterMap");
    entry_ref ref;
    if (file.GetRef(&ref) != B_OK || be_roster->Launch(&ref) < B_OK)
      Alert("CharacterMap을 열 수 없습니다.");
    return;
  }
  if (kind == 114) {
    Report(108, "");
    return;
  }
  if (kind == 115) {
    if (ApplySpots(data))
      return;
    if (!cell)
      return;
    auto a = RangeCommand(65);
    ChangeObject(a, data);
    return;
  }
  if (!page->spots.empty()) {
    Alert("떨어진 셀은 배경색·테두리·정렬·안 여백·내용 지우기를 지원합니다.");
    return;
  }
  bool inTable = (kind >= 70 && kind <= 77) || kind == 79 || kind == 80 || kind == 204;
  if (inTable && !cell) {
    Alert("셀을 먼저 선택하세요.");
    return;
  }
  if (cell && !inTable && kind != 83 && kind != 81 && (kind < 100 || kind == 118 || kind == 205)) {
    Alert("본문을 먼저 선택하세요.");
    return;
  }
  if (label && *label) {
    OpenQuick(kind, label);
    if (!quick)
      return;
    quickPrefix = data;
    if (kind == 70 || (kind == 204 && quickPrefix == "field:")) {
      vector<Entry> hits;
      auto a = selectedObject.op;
      a.kind = 106;
      if (Inspect(a, kind == 204 ? "field" : "", hits) && !hits.empty())
        quick->query->SetText(hits[0].label.c_str());
    }
    if (kind == 204 && quickPrefix != "field:") {
      bool series = quickPrefix.find("series-")==0;
      quick->query->SetText(series?"1 1":"1");
      quick->query->TextView()->SelectAll();
      quick->status->SetText(series?"예) 10 5   ·   10, 15, 20 순서로 덮어씁니다":"예) +n2 -t1  ·  2번 숫자 오름차순, 같으면 1번 문자 내림차순");
    }
    if (kind == 76)
      quick->status->SetText("예) #83BBCE #DEF3FA");
    if (kind == 81) { ChartEntry(0); return; }
    if (kind == 104)
      quick->status->SetText("굵게 · 기울임 · 밑줄 · 취소선 · 위 첨자 · 아래 첨자 · 외곽선 · 형광펜 · 12pt · 같은 모양");
    if (kind == 103) {
      quick->ignoreCase = quickPrefix == "(?i)";
      quick->wholeWord = quickPrefix == "(?w)";
      quick->SetOptions(0);
    }
    if (kind == 93 && (quickPrefix == "@copy " || quickPrefix == "@move " || quickPrefix == "@remove "))
      quick->status->SetText(quickPrefix=="@remove " ? "예) 양쪽 1" : "예) 양쪽 1 15 20   ·   양쪽 / 홀수 / 짝수");
    if (kind == 93 && quickPrefix == "@paragraph ")
      quick->status->SetText("예) 홀수 2 둘째 문단 · 다음 번호로 추가 · 문구를 빼면 내용 지우기");
    if (kind == 91 && quickPrefix == "@grid ")
      quick->status->SetText("줄 간격과 글자 간격을 mm로 입력하세요. 예) 8 5 · 0은 해제");
    if (kind == 96)
      quick->status->SetText("1 숫자  2 원  3 로마  4 영문  5 한글");
    return;
  }
  ExtraCommand(kind, data);
}
void AdvancedMenus(BMenuBar *bar, BMenu *edit, BMenu *input, BMenu *sheets,
                   BMenu *table, BMenu *obj, BMenu *format) {
  auto item = [](BMenu *menu, const char *title, int kind,
                 const char *value = "", const char *label = "") {
    auto m = new BMessage('more');
    m->AddInt32("kind", kind);
    m->AddString("label", label);
    m->AddString("value", value);
    menu->AddItem(new BMenuItem(title, m));
  };
  auto sub = [](BMenu *menu, const char *title) {
    auto b = new BMenu(title);
    menu->AddItem(b);
    return b;
  };
  auto plain = [](BMenu *menu, const char *title, uint32 what) {
    auto i = new BMenuItem(title, new BMessage(what));
    menu->AddItem(i);
    return i;
  };
  edit->AddSeparatorItem();
  item(edit, "문서 전체 찾기…", 103, "", "찾을 내용");
  item(edit, "대소문자 구분 없이 찾기…", 103, "(?i)", "찾을 내용");
  item(edit, "온전한 낱말 찾기…", 103, "(?w)", "찾을 낱말");
  item(edit, "문서 서식 찾기…", 104, "", "서식");
  auto spaces = sub(edit,"선택한 글 공백 정리");
  item(spaces,"문단 앞뒤 공백 지우기",207,"trim");
  item(spaces,"연속 공백을 한 칸으로",207,"fold");
  item(spaces,"일반 공백 모두 지우기",207,"remove");
  auto order = sub(edit, "문단 순서 정리");
  item(order, "가나다순", 205, "text-asc");
  item(order, "가나다 역순", 205, "text-desc");
  item(order, "작은 숫자부터", 205, "num-asc");
  item(order, "큰 숫자부터", 205, "num-desc");
  item(edit, "한자·한글 변환…", 101);
  item(edit, "간체로 변환", 100);
  item(edit, "번체로 변환", 100, "traditional");
  item(format, "모양 복사", 102);
  item(format, "모양 붙이기", 83);
  item(format, "글자 모양만 붙이기", 83, "char");
  item(format, "문단 모양만 붙이기", 83, "para");
  item(input, "전체 문자표 열기", 113);
  item(input, "범위 책갈피…", 84, "", "책갈피 이름");
  item(input, "책갈피 상호 참조…", 85, "", "연결할 책갈피");
  item(input, "책갈피 쪽 번호 참조…", 118, "", "연결할 책갈피");
  item(input, "참조 쪽 번호 새로 고침", 119);
  auto notes = sub(input, "주석 설정");
  item(notes, "각주 모양과 번호…", 96, "foot ", "모양 번호 · 시작 번호");
  item(notes, "미주 모양과 번호…", 96, "end ", "모양 번호 · 시작 번호");
  item(notes, "각주를 미주로", 97, "end");
  item(notes, "미주를 각주로", 97, "foot");
  auto shapes = sub(obj, "그리기");
  item(shapes, "사각형", 86, "rectangle");
  item(shapes, "타원", 86, "ellipse");
  item(shapes, "선", 86, "line");
  item(shapes, "삼각형", 86, "polygon");
  item(shapes, "호", 86, "arc");
  item(shapes, "자유곡선", 153);
  item(shapes, "직선 화살표", 86, "connector-straight-arrow");
  item(shapes, "꺾인 화살표", 86, "connector-stroke-arrow");
  item(shapes, "곡선 화살표", 86, "connector-arc-arrow");
  item(shapes, "도형 묶기…", 125, "", "도형 번호 목록");
  item(shapes, "묶음 풀기…", 126, "", "그룹 번호");
  item(shapes, "크기·색 바꾸기…", 87, "", "번호 폭 높이 색상");
  item(shapes, "도형 삭제…", 88, "", "도형 번호");
  item(obj, "차트 값 직접 편집…", 81, "", "번호 값,값 …");
  item(obj, "차트 항목명 편집…", 81, "@labels ", "번호 항목명");
  item(obj, "차트 항목·계열 추가 및 삭제…",81,"@matrix ","차트 데이터");
  item(obj, "차트 행과 열 바꾸기…",81,"@transpose ","차트 전환");
  item(obj, "차트 계열명 편집…", 81, "@names ", "번호 계열명");
  auto sec = sub(sheets, "구역 설정");
  item(sec, "구역 나누기", 89);
  item(sec, "앞 구역에 합치기", 90);
  item(sec, "시작 번호…", 91, "", "쪽 그림 표 수식");
  item(sec, "첫 쪽 머리말·꼬리말 숨김", 91,
       R"({"hideHeader":true,"hideFooter":true})");
  item(sec, "첫 쪽 머리말·꼬리말 표시", 91,
       R"({"hideHeader":false,"hideFooter":false})");
  auto firstPage = sub(sec, "첫 쪽 표시");
  item(firstPage, "바탕쪽 숨기기",91,R"({"hideMasterPage":true})");
  item(firstPage, "바탕쪽 보이기",91,R"({"hideMasterPage":false})");
  item(firstPage, "테두리 숨기기",91,R"({"hideBorder":true})");
  item(firstPage, "테두리 보이기",91,R"({"hideBorder":false})");
  item(firstPage, "배경 숨기기",91,R"({"hideFill":true})");
  item(firstPage, "배경 보이기",91,R"({"hideFill":false})");
  item(sec,"기본 탭 간격…",91,"@tabs ","탭 간격 (mm)");
  item(sec,"줄·글자 격자…",91,"@grid ","줄 글자 (mm)");
  item(sec,"격자 해제",91,R"({"lineGrid":0,"charGrid":0})");
  item(sec, "가로쓰기", 95, "0");
  item(sec, "세로쓰기", 95, "1");
  item(sec, "단 너비와 간격…", 92, "", "폭 간격 폭 … (mm)");
  item(sheets, "바탕쪽 문구 편집…", 93, "", "양쪽 바탕쪽");
  item(sheets, "양쪽 바탕쪽 지우기", 94);
  for (bool odd : {true, false}) {
    item(sheets, odd ? "홀수 쪽 바탕쪽 편집…" : "짝수 쪽 바탕쪽 편집…", 93,
         odd ? "@odd " : "@even ", "바탕쪽 문구");
    item(sheets, odd ? "홀수 쪽 바탕쪽 지우기" : "짝수 쪽 바탕쪽 지우기", 94,
         odd ? "@odd" : "@even");
  }
  item(sheets,"바탕쪽 문단 편집·추가…",93,"@paragraph ","범위 문단번호 문구");
  auto master = sub(sheets, "바탕쪽 그림·도형");
  item(master,"본문에서 복사…",93,"@copy ","범위 번호 X Y (mm)");
  item(master,"위치 바꾸기…",93,"@move ","범위 번호 X Y (mm)");
  item(master,"삭제…",93,"@remove ","범위 번호");
  auto sortRows = sub(table, "셀 블록 정렬");
  for (bool header : {false,true}) {
    auto rows = sub(sortRows,header?"첫 줄 제외":"선택한 모든 줄");
    item(rows,"가나다순",204,header?"text-asc-header":"text-asc");
    item(rows,"가나다 역순",204,header?"text-desc-header":"text-desc");
    item(rows,"작은 숫자부터",204,header?"num-asc-header":"num-asc");
    item(rows,"큰 숫자부터",204,header?"num-desc-header":"num-desc");
  }
  for (bool columns : {false,true}) {
    auto direction = sub(sortRows,columns?"열 정렬 · 기준 행 지정":"행 정렬 · 기준 열 지정");
    for (bool header : {false,true}) {
      auto scope=sub(direction,header?(columns?"첫 열 제외":"첫 행 제외"):"선택한 범위 전체");
      for (auto entry : {std::make_pair("가나다순…","text-asc"),std::make_pair("가나다 역순…","text-desc"),std::make_pair("작은 숫자부터…","num-asc"),std::make_pair("큰 숫자부터…","num-desc")}) {
        string prefix=string(columns?"columns-":"")+entry.second+(header?"-header:":":");
        item(scope,entry.first,204,prefix.c_str(),columns?"기준 행 번호":"기준 열 번호");
      }
    }
  }
  auto sequence=sub(table,"연속 번호 채우기");
  item(sequence,"가로로 채우기…",204,"series-row:","시작값과 증가값");
  item(sequence,"세로로 채우기…",204,"series-col:","시작값과 증가값");
  auto flip = sub(table,"셀 내용 뒤집기");
  item(flip,"상하 뒤집기",204,"flip-y");
  item(flip,"좌우 뒤집기",204,"flip-x");
  auto cellFields = sub(table,"셀 필드");
  item(cellFields,"이름 지정…",204,"field:","셀 필드 이름");
  item(cellFields,"이름 지우기",204,"field:");
  auto wrap = sub(table, "셀 안의 줄 바꿈");
  item(wrap,"자동 줄 바꿈",204,"wrap-break");
  item(wrap,"셀 너비에 맞춰 줄이기",204,"wrap-fit");
  item(wrap,"한 줄로 유지",204,"wrap-keep");
  item(table,"표 전체 행과 열 바꾸기",204,"transpose");
  auto grid = sub(table, "표 그리기·변환");
  item(grid, "본문에 표 그리기", 109);
  item(grid, "셀에 선 그리기", 111);
  item(grid, "셀 경계 지우개", 112);
  item(grid, "선택한 문자열을 표로", 78);
  item(grid, "표를 문자열로", 79);
  item(grid, "셀에 표 넣기…", 73, "", "줄 수 · 칸 수");
  item(grid, "안쪽 표 셀 편집…", 74, "", "줄 칸 내용");
  item(grid,"블록으로 영역 차트 만들기",80,"area");
  item(grid,"블록으로 원형 차트 만들기",80,"pie");
  item(grid,"블록으로 도넛 차트 만들기",80,"doughnut");
  item(grid, "블록으로 막대 차트 만들기", 80);
  item(grid, "블록으로 꺾은선 차트 만들기", 80, "line");
  auto appearance = sub(table, "표마당");
  item(appearance, "푸른 줄무늬", 76, "blue");
  item(appearance, "초록 줄무늬", 76, "green");
  item(appearance, "회색 줄무늬", 76, "gray");
  item(appearance, "주황 줄무늬", 76, "orange");
  item(appearance, "줄무늬 색 직접 지정…", 76, "", "제목색 · 줄무늬색");
  item(appearance, "선택 영역 바깥선", 75);
  item(appearance, "바깥선 지우기", 75, "none");
  item(appearance, "셀 세로쓰기", 115, R"({"textDirection":1})");
  item(appearance, "셀 가로쓰기", 115, R"({"textDirection":0})");
  item(table, "셀 모양·개체 복사", 110);
  item(table, "셀 모양·개체 붙이기", 77);
  auto calc = sub(table, "계산식");
  item(calc, "입력·수정…", 70, "", "계산식");
  item(calc, "계산식 지우기", 71);
  item(calc, "다시 계산", 72);
  auto review = new BMenu("검토");
  bar->AddItem(review);
  trackingMenu = plain(review, "변경 내용 추적", 'rvon');
  plain(review, "변경 내역 보기", 'rvls');
  plain(review, "마지막 변경 거부", 'rvbk');
  plain(review, "변경 모두 수락", 'rvok');
  plain(review, "변경 모두 거부", 'rvno');
  plain(review, "다른 문서와 비교…", 'diff');
  item(review, "교정 메모…", 98, "", "선택 범위 교정");
  item(review, "교정 부호·메모 보기", 114);
  plain(review, "변경 작성자 설정…", 'rvan');
  plain(review, "작성자별 변경 내역", 'rval');
  plain(review, "작성자별 수락·거부…", 'rvad');
  auto marks = sub(review, "교정 부호");
  item(marks, "삭제", 98, "⌫ 삭제");
  item(marks, "삽입", 98, "∧ 삽입 ");
  item(marks, "띄우기", 98, "∨ 띄우기");
  item(marks, "붙이기", 98, "⌒ 붙이기");
  item(marks, "바꾸기…", 98, "교체 → ", "바꿀 글자");
}

bool reviewDirty = false;
bool PackReview(string &disk, const string &key, bool xml, const string &current) {
  string records = "RHR1";
  if (baseline.bytes != current) {
    auto record = [&](const string &bytes) {
      Job snapshot(bytes, 0);
      snapshot.hwpx = xml;
      if (!key.empty()) {
        snapshot.op.kind = 121;
        snapshot.op.value = key.data();
        snapshot.op.len = key.size();
      } else if (bytes.empty()) {
        snapshot.op.kind = 21;
      }
      if (snapshot.op.kind && !snapshot.Execute()) {
        Alert(snapshot.output);
        return false;
      }
      const auto &data = snapshot.op.kind ? snapshot.output : bytes;
      uint32 size = data.size();
      if (records.size() + data.size() + disk.size() + 4 > 128 * 1024 * 1024) {
        Alert("변경 기록을 포함하면 128 MiB를 넘습니다. 변경을 검토한 뒤 수락하세요.");
        return false;
      }
      for (int i = 0; i < 4; ++i)
        records.push_back(char(size >> (8 * i)));
      records += data;
      return true;
    };
    if (!record(baseline.bytes))
      return false;
    // Never include undo snapshots preceding the start of tracking.
    auto it = std::find_if(past.rbegin(), past.rend(), [&](const Version &v) {
      return v.bytes == baseline.bytes;
    });
    if (it != past.rend()) {
      for (auto p = it.base(); p != past.end(); ++p)
        if (!record(p->bytes))
          return false;
      if (paper->dirty && source != baseline.bytes && !record(source))
        return false;
    }
  }
  Job pack(disk, 0);
  pack.op.kind = 123;
  pack.op.a = !key.empty();
  if (key.empty()) {
    pack.op.para = reviewAuthor.size();
    pack.op.index = reviewSource.size();
    records.insert(0, reviewSource);
    records.insert(0, reviewAuthor);
  }
  pack.op.value = records.data();
  pack.op.len = records.size();
  if (!pack.Execute()) {
    Alert(pack.output);
    return false;
  }
  disk.swap(pack.output);
  return true;
}
