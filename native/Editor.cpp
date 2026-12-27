#include "EnglishCase.h"
#include "KeyConvert.h"
#include <Alert.h>
#include <Application.h>
#include <Bitmap.h>
#include <Button.h>
#include <Clipboard.h>
#include <FilePanel.h>
#include <Input.h>
#include <ListItem.h>
#include <ListView.h>
#include <MenuBar.h>
#include <MenuField.h>
#include <MenuItem.h>
#include <Path.h>
#include <PopUpMenu.h>
#include <PrintJob.h>
#include <Roster.h>
#include <Screen.h>
#include <ScrollBar.h>
#include <ScrollView.h>
#include <StringView.h>
#include <TextControl.h>
#include <TextView.h>
#include <Window.h>
#include <algorithm>
#include <cmath>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <fstream>
#include <memory>
#include <pthread.h>
#include <string>
#include <sys/stat.h>
#include <unistd.h>
#include <vector>

using std::string;
using std::vector;
struct Style {
  uint32_t offset;
  int32_t size;
  uint32_t face;
};
using Receiver = void (*)(void *, const char *, size_t, const Style *, size_t,
                          int);
extern "C" uint32_t renku_live_revision();
extern "C" void hwp_process(const char *, size_t, size_t, const char *, size_t,
                            const Style *, size_t, bool, void *, Receiver);

struct Action {
  uint32_t kind = 0, para = 0, index = 0, cell = 0, a = 0, b = 0;
  const char *value = nullptr;
  size_t len = 0;
};
struct Entry {
  Action op;
  string label;
};
extern "C" void hwp_action(const char *, size_t, size_t, const Action *, bool,
                           void *, Receiver, void (*)(void *, const Action *));
struct Job {
  Action op;
  vector<Entry> items;
  vector<Action> edits;
  static void Emit(void *ptr, const Action *a) {
    auto &j = *static_cast<Job *>(ptr);
    j.items.push_back({*a, string(a->value, a->len)});
    j.items.back().op.value = nullptr;
    j.items.back().op.len = 0;
  }
  const string &source;
  size_t section;
  const char *text = nullptr;
  size_t length = 0;
  bool hwpx = false;
  vector<Style> styles;
  string output;
  int sections = 0;
  Job(const string &src, size_t index) : source(src), section(index) {}
  static void Receive(void *ptr, const char *bytes, size_t n, const Style *runs,
                      size_t count, int result) {
    auto &j = *static_cast<Job *>(ptr);
    j.sections = result;
    j.output.assign(bytes, n);
    if (count)
      j.styles.assign(runs, runs + count);
  }
  static void *Work(void *ptr) {
    auto &j = *static_cast<Job *>(ptr);
    if (j.op.kind) {
      struct Input {
        const char *text;
        size_t length;
        const Style *runs;
        size_t count;
        const Action *edits;
        size_t editCount;
      };
      Input input{j.text,          j.length,       j.styles.data(),
                  j.styles.size(), j.edits.data(), j.edits.size()};
      if (j.op.kind >= 20 && j.text) {
        j.op.value = reinterpret_cast<const char *>(&input);
        j.op.len = sizeof(input);
      }
      hwp_action(j.source.data(), j.source.size(), j.section, &j.op, j.hwpx,
                 ptr, Receive, Emit);
      return nullptr;
    }
    hwp_process(j.source.data(), j.source.size(), j.section, j.text, j.length,
                j.styles.data(), j.styles.size(), j.hwpx, ptr, Receive);
    return nullptr;
  }
  bool Execute() {
    // Layout and parsing need more stack than a Haiku window thread.
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, 32 * 1024 * 1024);
    pthread_t worker;
    int error = pthread_create(&worker, &attr, Work, this);
    pthread_attr_destroy(&attr);
    if (error) {
      output = strerror(error);
      return false;
    }
    pthread_join(worker, nullptr);
    return sections != 0;
  }
};

static bool Read(const string &path, string &out) {
  std::ifstream f(path, std::ios::binary | std::ios::ate);
  if (!f || f.tellg() <= 0 || f.tellg() > 128 * 1024 * 1024)
    return false;
  out.resize(f.tellg());
  f.seekg(0);
  return bool(f.read(&out[0], out.size()));
}
static bool Write(const string &path, const string &data) {
  string tmp = path + ".XXXXXX";
  int fd = mkstemp(tmp.data());
  if (fd < 0)
    return false;
  size_t pos = 0;
  while (pos < data.size()) {
    ssize_t n = write(fd, data.data() + pos, data.size() - pos);
    if (n <= 0)
      break;
    pos += n;
  }
  bool ok = pos == data.size() && fsync(fd) == 0;
  if (close(fd) == 0 && ok && rename(tmp.c_str(), path.c_str()) == 0)
    return true;
  unlink(tmp.c_str());
  return false;
}
static bool Ends(const string &path, const char *ext) {
  size_t n = strlen(ext);
  return path.size() >= n && !strcasecmp(path.c_str() + path.size() - n, ext);
}
static void Alert(const string &reason) {
  (new BAlert("RenkuHWP", reason.c_str(), "확인", nullptr, nullptr,
              B_WIDTH_AS_USUAL, B_WARNING_ALERT))
      ->Go();
}

enum {
  NewDoc = 'newd',
  OpenDoc = 'open',
  SaveDoc = 'save',
  SaveAs = 'svas',
  Bold = 'bold',
  Italic = 'ital',
  Bigger = 'size',
  Smaller = 'smal',
  Prev = 'prev',
  Next = 'next',
  Changed = 'chng'
};
// BTextView otherwise starts inline Hangul composition before a selected
// range. Remove that range once, before the input server sets its anchor.
class InputView : public BTextView {
public:
  using BTextView::BTextView;
  void MessageReceived(BMessage *m) override {
    int32 op;
    bool inlineOnly = false;
    if (IsEditable() && m->what == B_INPUT_METHOD_EVENT &&
        m->FindInt32("be:opcode", &op) == B_OK &&
        op == B_INPUT_METHOD_STARTED &&
        m->FindBool("be:inline_only", &inlineOnly) == B_OK && inlineOnly) {
      int32 start, end;
      GetSelection(&start, &end);
      if (start < end)
        Delete(start, end);
    }
    BTextView::MessageReceived(m);
  }
};
class Paper : public InputView {
public:
  // Only explicit insertion overrides are tracked here. Other inserted text
  // inherits the original document's script-specific font from rHWP.
  vector<Action> edits;
  // Signed tracking values include -1. Keep the unset marker outside the range.
  int32 pendingEffects[16] = {-1000,-1000,-1000,-1000,-1000,-1000,
                              -1000,-1000,-1000,-1000,-1000,-1000,-1000,-1000,-1000,-1000};
  int32 language = 0;
  int32 pendingSlots[7][5] = {};
  bool hasSlot[7][5] = {};
  int32 pendingInk[4] = {-1, -1, -1, -1};
  int32 pen = -1;
  int32 pendingAt = -1, pendingFont = -1, pendingSize = 0;
  void ResetPending() {
    for (auto &v : pendingInk)
      v = -1;
    for (auto &v : pendingEffects) v = -1000;
    memset(hasSlot, 0, sizeof(hasSlot));
    pendingAt = pendingFont = -1;
    pendingSize = 0;
  }
  void CheckPending(int32 a, int32 b) {
    if (a != b || a != pendingAt)
      ResetPending();
  }
  bool pictureSelected = false, cellBlock = false;
  bool dirty = false, loading = false, inCell = false;
  Paper(BRect r)
      : InputView(r, "본문", BRect(44, 36, r.Width() - 44, r.Height() - 36),
                  B_FOLLOW_NONE) {
    SetStylable(true);
    SetWordWrap(true);
    SetDoesUndo(true);
    SetViewColor(255, 255, 255);
    SetInsets(44, 36, 44, 36);
    SetTabWidth(56);
  }
  void KeyDown(const char *bytes, int32 n) override {
    if (inCell && n == 1) {
      int32 key = 0;
      if (bytes[0] == B_FUNCTION_KEY &&
          Window()->CurrentMessage()->FindInt32("key", &key) == B_OK &&
          key == B_F5_KEY) {
        Window()->PostMessage('begb');
        return;
      }
      if (cellBlock) {
        switch (bytes[0]) {
        case 'm':
        case 'M':
          Window()->PostMessage('mcel');
          return;
        case 's':
        case 'S':
          Window()->PostMessage('scel');
          return;
        case 'h':
        case 'H':
          Window()->PostMessage('eqht');
          return;
        case 'w':
        case 'W':
          Window()->PostMessage('eqwd');
          return;
        case B_DELETE:
          Window()->PostMessage('bclr');
          return;
        }
      }
      if (cellBlock && bytes[0] >= B_LEFT_ARROW && bytes[0] <= B_DOWN_ARROW) {
        BMessage m('arrb');
        m.AddInt32("key", bytes[0]);
        Window()->PostMessage(&m);
        return;
      }
    }
    if (pictureSelected) {
      if (n == 1 && (bytes[0] == B_DELETE || bytes[0] == B_BACKSPACE))
        Window()->PostMessage('odel');
      if (n == 1 && bytes[0] == B_ESCAPE)
        Window()->PostMessage('oend');
      return;
    }
    if (pen >= 0 && n == 1 && bytes[0] == B_ESCAPE) {
      Window()->PostMessage('pOff');
      return;
    }
    if (inCell && n == 1 && (bytes[0] == B_ESCAPE || bytes[0] == B_TAB)) {
      BMessage m('cell');
      m.AddInt32("step", bytes[0] == B_ESCAPE          ? 0
                         : (modifiers() & B_SHIFT_KEY) ? -1
                                                       : 1);
      Window()->PostMessage(&m);
      return;
    }
    if (n == 1 && (bytes[0] == B_UP_ARROW || bytes[0] == B_DOWN_ARROW) &&
        !(modifiers() & (B_SHIFT_KEY | B_COMMAND_KEY))) {
      BMessage m('vert');
      m.AddBool("down", bytes[0] == B_DOWN_ARROW);
      Window()->PostMessage(&m);
      return;
    }
    if (n == 1 && SyllableKey(bytes[0]))
      return;
    InputView::KeyDown(bytes, n);
  }
  // A conjoining jamo syllable occupies one caret stop even when the
  // underlying BTextView stores it as two or three UTF-8 scalars.
  bool SyllableKey(char key) {
    bool left = key == B_LEFT_ARROW || key == B_BACKSPACE;
    if (!left && key != B_RIGHT_ARROW && key != B_DELETE)
      return false;
    if (modifiers() & (B_SHIFT_KEY | B_COMMAND_KEY | B_CONTROL_KEY | B_OPTION_KEY))
      return false;
    int32 at, end;
    GetSelection(&at, &end);
    if (at != end)
      return false;
    auto jamo = [&](int32 pos) -> int {
      if (pos < 0 || pos + 3 > TextLength())
        return 0;
      auto p = (const unsigned char *)Text() + pos;
      if ((p[0] & 240) != 224 || (p[1] & 192) != 128 || (p[2] & 192) != 128)
        return 0;
      int c = ((p[0] & 15) << 12) | ((p[1] & 63) << 6) | (p[2] & 63);
      if ((c >= 0x1100 && c <= 0x115f) || (c >= 0xa960 && c <= 0xa97c))
        return 1;
      if ((c >= 0x1160 && c <= 0x11a7) || (c >= 0xd7b0 && c <= 0xd7c6))
        return 2;
      if ((c >= 0x11a8 && c <= 0x11ff) || (c >= 0xd7cb && c <= 0xd7fb))
        return 3;
      return c == 0x302e || c == 0x302f ? 4 : 0;
    };
    for (int32 start = at - (left ? 12 : 9); start <= at; start += 3) {
      if (jamo(start) != 1 || jamo(start + 3) != 2)
        continue;
      int32 stop = start + 6;
      if (jamo(stop) == 3)
        stop += 3;
      if (jamo(stop) == 4)
        stop += 3;
      if (left ? (at <= start || at > stop) : (at < start || at >= stop))
        continue;
      if (key == B_BACKSPACE || key == B_DELETE) {
        if (!IsEditable())
          return false;
        Select(start, stop);
        InputView::KeyDown(&key, 1);
      } else {
        int32 offset = left ? start : stop;
        Select(offset, offset);
        ScrollToSelection();
      }
      return true;
    }
    return false;
  }
  void Mark() {
    if (!loading) {
      dirty = true;
      Window()->PostMessage(Changed);
    }
  }
  void InsertText(const char *s, int32 n, int32 pos,
                  const text_run_array *runs) override {
    BTextView::InsertText(s, n, pos, runs);
    if (!loading && n > 0) {
      uint32 at = pos;
      for (auto &e : edits) {
        if (e.para >= at)
          e.para += n;
        if (e.index > at)
          e.index += n;
      }
      if (pendingAt == pos) {
        auto extend = [&](uint32 format, int32 value) {
          if (format < 23 ? value < 0 : value == -1000)
            return;
          for (auto it = edits.rbegin(); it != edits.rend(); ++it) {
            if (it->a != format)
              continue;
            if (it->index == at && it->b == uint32(value)) {
              it->index += n;
              return;
            }
            break;
          }
          edits.push_back(
              Action{0, at, at + uint32(n), 0, format, uint32(value)});
        };
        extend(16, pendingFont);
        for (int k = 0; k < 4; k++)
          extend(18 + k, pendingInk[k]);
        for (int k = 0; k < 16; ++k)
          extend(23 + k, pendingEffects[k]);
        for(int script=0;script<7;++script) {
          const int ops[] = {16,26,27,29,30};
          for(int k=0;k<5;++k) if(hasSlot[script][k])
            extend(ops[k] | ((script+1)<<16),pendingSlots[script][k]);
        }
        if (pendingSize) {
          BFont f;
          GetFontAndColor(pos, &f);
          f.SetSize(pendingSize * 0.015f);
          SetFontAndColor(pos, pos + n, &f, B_FONT_SIZE);
        }
        pendingAt += n;
      }
    }
    Mark();
  }
  void DeleteText(int32 a, int32 b) override {
    BTextView::DeleteText(a, b);
    if (!loading && b > a) {
      auto shift = [=](int32 x) {
        return x <= a ? x : x < b ? a : x - (b - a);
      };
      if (pendingAt == b)
        pendingAt = a;
      for (auto &e : edits) {
        e.para = shift(e.para);
        e.index = shift(e.index);
      }
      edits.erase(
          std::remove_if(edits.begin(), edits.end(),
                         [](const Action &e) { return e.para == e.index; }),
          edits.end());
    }
    Mark();
  }
  void Format(uint32 action) {
    int32 a, b;
    GetSelection(&a, &b);
    BFont font;
    GetFontAndColor(a, &font);
    uint16 bit = action == Bold ? B_BOLD_FACE : B_ITALIC_FACE;
    uint16 face = (font.Face() & (B_BOLD_FACE | B_ITALIC_FACE)) ^ bit;
    font.SetFace(face ? face : uint16(B_REGULAR_FACE));
    SetFontAndColor(a, b, &font, B_FONT_FACE);
    Mark();
    MakeFocus();
  }
  void Apply(Job &j) {
    loading = true;
    edits.clear();
    ResetPending();
    SetDoesUndo(false);
    SetText(j.output.data(), (int32)j.output.size());
    BFont f(be_plain_font);
    f.SetSize(15);
    rgb_color ink = {28, 36, 48, 255};
    SetFontAndColor(0, TextLength(), &f, B_FONT_ALL, &ink);
    for (size_t k = 0; k < j.styles.size(); k++) {
      Style r = j.styles[k];
      uint16 face =
          ((r.face & 1) ? B_BOLD_FACE : 0) | ((r.face & 2) ? B_ITALIC_FACE : 0);
      f.SetFace(face ? face : uint16(B_REGULAR_FACE));
      f.SetSize(r.size * 0.015f);
      SetFontAndColor(r.offset,
                      k + 1 < j.styles.size() ? j.styles[k + 1].offset
                                              : TextLength(),
                      &f, B_FONT_ALL, &ink);
    }
    Select(0, 0);
    ScrollToOffset(0);
    MakeFocus();
    SetDoesUndo(true);
    loading = dirty = false;
  }
  void Collect(Job &j) {
    j.edits = edits;
    j.text = TextLength() ? Text() : "";
    j.length = TextLength();
    if (!j.length)
      return;
    text_run_array *a = RunArray(0, TextLength());
    if (!a)
      return;
    for (int32 i = 0; i < a->count; i++) {
      const auto &r = a->runs[i];
      uint16 f = r.font.Face();
      j.styles.push_back(
          {(uint32_t)r.offset, (int32_t)std::lround(r.font.Size() / 0.015f),
           ((f & B_BOLD_FACE) ? 1u : 0u) | ((f & B_ITALIC_FACE) ? 2u : 0u)});
    }
    FreeRunArray(a);
  }
};

// clang-format off
#include "ToolButton.h"
#include "FormatBar.h"
#include "Objects.h"
#include "BandCanvas.h"
#include "Page.h"
#include "Folio.h"
#include "PageSetup.h"
#include "Toolbar.h"
// clang-format on
#include "QuickBar.h"
class InnerView : public InputView {
public:
  string prefix, previous;
  InnerView(BRect box, const string &path, const string &text)
      : InputView(box, "안쪽 셀", BRect(3, 1, box.Width() - 2, box.Height()),
                  B_FOLLOW_NONE),
        prefix(path), previous(text) {
    SetWordWrap(true);
    SetViewColor(227, 241, 255);
    BFont font(be_plain_font);
    font.SetSize(std::clamp(box.Height() * .67f, 11.f, 19.f));
    SetFontAndColor(&font);
    SetText(text.c_str());
    SelectAll();
  }
  void KeyDown(const char *text, int32 count) override {
    if (count == 1 && text[0] == B_ENTER && (modifiers() & B_SHIFT_KEY)) {
      InputView::KeyDown("\n", 1);
      return;
    }
    if (count == 1 && (text[0] == B_ENTER || text[0] == B_ESCAPE)) {
      Window()->PostMessage(text[0] == B_ENTER ? 'inok' : 'inno');
      return;
    }
    InputView::KeyDown(text, count);
  }
};

#include "Characters.h"
class Editor : public BWindow {
#include "Advanced.inc"
#include "AutoText.inc"
  void Characters() {
    int dest=0;
    if (activeBand) dest=4;
    else if (inner) dest=3;
    else if (quick && quick->query->TextView()->IsFocus()) dest=1;
    else if (quick && quick->replacement && quick->replacement->TextView()->IsFocus()) dest=2;
    (new CharacterPicker(this,dest,formatBar->FontNames()))->Show();
  }
  void DispatchMessage(BMessage *m, BHandler *target) override {
    int32 key=0;
    if ((m->what==B_KEY_DOWN||m->what==B_UNMAPPED_KEY_DOWN) &&
        m->FindInt32("key",&key)==B_OK && key==B_F10_KEY && (modifiers()&B_CONTROL_KEY)) {
      Characters();return;
    }
    int32 raw;
    if (m->what == B_KEY_DOWN && (modifiers() & B_CONTROL_KEY) &&
        !(modifiers() & (B_OPTION_KEY | B_COMMAND_KEY | B_SHIFT_KEY)) &&
        m->FindInt32("raw_char", &raw) == B_OK &&
        (raw == 'f' || raw == 'h')) {
      PostMessage('fs36');
      return;
    }
    const char *bytes;
    if (m->what == B_KEY_DOWN && page && page->drawingTool &&
        m->FindString("bytes", &bytes) == B_OK && bytes[0] == B_ESCAPE) {
      page->drawingTool = 0;
      page->drawingLine = false;
      page->Invalidate();
      pageStatus->SetText("그리기 취소");
      return;
    }
    if (quick && m->what == B_KEY_DOWN &&
        (target == quick->query->TextView() ||
         (quick->replacement && target == quick->replacement->TextView())) &&
        m->FindString("bytes", &bytes) == B_OK &&
        (bytes[0] == B_ENTER || bytes[0] == B_ESCAPE)) {
      bool previous = (quick->kind == 54 || quick->kind == 103 || quick->kind == 104)
                   && (modifiers() & B_SHIFT_KEY);
      PostMessage(bytes[0] == B_ESCAPE ? 'qend' : previous ? 'qprv' : 'qrun');
      return;
    }
    BWindow::DispatchMessage(m, target);
  }
  void TextCommand(uint32 command, const char *symbol = nullptr, int32 face = -1) {
    CloseQuick();
    if (activeBand || paper->cellBlock || (objectTools && !cell)) {
      Alert("본문이나 셀 안에서 글자를 선택하세요.");
      return;
    }
    int32 l, r;
    paper->GetSelection(&l, &r);
    bool grouping = command == 'cmad' || command == 'cmrm';
    if (grouping && cell && l == r) {
      l = 0;
      r = paper->TextLength();
    }
    string text(paper->Text() + l, r - l), output;
    if (symbol)
      output = symbol;
    else if (command=='k2en'||command=='en2k'||command=='en3k'||command=='kspl'||command=='kjon') {
      if(text.empty()){Alert("바꿀 글자를 먼저 선택하세요.");return;}
      using namespace keyconvert;
      output=convert(text,command=='en2k'?Two:command=='en3k'?Three:command=='k2en'?English:command=='kspl'?Split:Join);
      if(output==text) return;
    } else if (command == 'xsen' || command == 'xwrd' || command == 'xinv') {
      if (text.empty()) { Alert("바꿀 글자를 먼저 선택하세요."); return; }
      output = EnglishCase::convert(text, command == 'xsen' ? EnglishCase::Sentence :
          command == 'xwrd' ? EnglishCase::Word : EnglishCase::Invert);
      if (output == text) return;
    } else if (grouping) {
      size_t start =
          (!text.empty() && (text[0] == '-' || text[0] == '+')) ? 1 : 0;
      size_t end = text.find('.');
      if (end == string::npos)
        end = text.size();
      string whole = text.substr(start, end - start);
      whole.erase(std::remove(whole.begin(), whole.end(), ','), whole.end());
      if (whole.empty() ||
          whole.find_first_not_of("0123456789") != string::npos ||
          (end < text.size() &&
           text.find_first_not_of("0123456789", end + 1) != string::npos)) {
        Alert("숫자 하나를 선택하세요.");
        return;
      }
      output = text.substr(0, start);
      for (size_t i = 0; i < whole.size(); ++i) {
        if (command == 'cmad' && i && (whole.size() - i) % 3 == 0)
          output += ',';
        output += whole[i];
      }
      output += text.substr(end);
      if (text == output)
        return;
    } else if (command == 'xday' || command == 'xtim') {
      time_t now = time(nullptr);
      struct tm here;
      localtime_r(&now, &here);
      char buf[40];
      strftime(buf, sizeof buf, command == 'xday' ? "%Y-%m-%d" : "%H:%M",
               &here);
      output = buf;
    } else {
      if (text.empty()) {
        Alert("변환할 글자를 먼저 선택하세요.");
        return;
      }
      for (size_t i = 0; i < text.size(); ++i) {
        unsigned char c = text[i];
        if (command == 'xupp' && c >= 'a' && c <= 'z')
          c -= 32;
        if (command == 'xlow' && c >= 'A' && c <= 'Z')
          c += 32;
        if (command == 'xful' && c >= 32 && c <= 126) {
          unsigned code = c == 32 ? 0x3000 : c + 0xfee0;
          output += char(0xe0 | (code >> 12));
          output += char(0x80 | ((code >> 6) & 63));
          output += char(0x80 | (code & 63));
          continue;
        }
        if (command == 'xhlf' && i + 2 < text.size() && (c & 0xf0) == 0xe0) {
          unsigned code =
              ((c & 15) << 12) | ((text[i + 1] & 63) << 6) | (text[i + 2] & 63);
          if (code == 0x3000 || (code >= 0xff01 && code <= 0xff5e)) {
            c = code == 0x3000 ? 32 : code - 0xfee0;
            i += 2;
          }
        }
        output += char(c);
      }
      if (output == text)
        return;
    }
    // BTextView's insertion style may reset to the view default while the
    // picker has focus. Carry the adjacent run across a selection replacement.
    text_run_array *inherit = nullptr;
    if (command == 'xsen' || command == 'xwrd' || command == 'xinv' ||
        command == 'xupp' || command == 'xlow') {
      inherit = paper->RunArray(l,r);
    } else if (symbol && paper->TextLength() > 0) {
      int32 pos = l;
      if (l == r && pos > 0 && paper->Text()[pos-1] != '\n') {
        do { --pos; } while (pos > 0 && (paper->Text()[pos] & 0xc0) == 0x80);
      }
      if (pos < paper->TextLength()) {
        int32 after = pos+1;
        while (after < paper->TextLength() && (paper->Text()[after] & 0xc0) == 0x80) ++after;
        inherit = paper->RunArray(pos,after);
        if (inherit && inherit->count) inherit->runs[0].offset = 0;
      }
    }
    if (l < r)
      paper->Delete(l, r);
    int32 previousFace = paper->pendingFont;
    int32 previousAt = paper->pendingAt;
    if (face >= 0) {
      paper->pendingAt = l;
      paper->pendingFont = face;
    }
    paper->Insert(l, output.data(), output.size(), inherit);
    if (inherit) BTextView::FreeRunArray(inherit);
    if (face >= 0) {
      paper->pendingFont = previousFace;
      if (previousAt != l) paper->pendingAt = previousAt;
    }
    int32 end = l + output.size();
    paper->Select(command == 'xday' || command == 'xtim' || symbol ? end : l,
                  end);
    paper->MakeFocus();
  }
  QuickBar *quick = nullptr;
  void CloseQuick() {
    if (!quick)
      return;
    quick->RemoveSelf();
    delete quick;
    quick = nullptr;
    formatBar->Show();
    paper->MakeFocus();
  }
  void OpenQuick(uint32 kind, const char *label) {
    if (quick && quick->kind == kind && kind != 204) {
      quick->query->MakeFocus();
      quick->query->TextView()->SelectAll();
      return;
    }
    CloseQuick();
    if (!FinishBand())
      return;
    if (cell && kind < 70 && kind != 54 && kind != 50) {
      Alert("본문에서 삽입 위치를 선택하세요.");
      return;
    }
    if (!cell && !FinishObject())
      return;
    if (kind < 70 || (kind >= 100 && kind != 204))
      ClearBlock();
    quickPrefix.clear();
    quick = new QuickBar(formatBar->Frame(), kind, label);
    formatBar->Hide();
    formatBar->Parent()->AddChild(quick);
    quick->query->MakeFocus();
  }
  int32 composeShape=0, composeStack=0;
  void InlineControl(uint32 kind,const string &value) {
    if(activeBand || paper->cellBlock || (objectTools && !cell)) {
      Alert("본문 또는 표 셀 안에서 사용할 수 있습니다.");
      return;
    }
    int32 l,h;
    paper->GetSelection(&l,&h);
    Action op{kind,uint32(composeShape),uint32(composeStack),uint32(cell),uint32(l),uint32(h)};
    if(kind==189 && (new BAlert("삭제","덧말 또는 겹친 글자를 본말과 함께 지울까요?","취소","지우기"))->Go()!=1) return;
    if(ChangeObject(op,value)) CloseQuick();
  }
  void Query(uint32 what) {
    if (!quick)
      return;
    uint32 kind = quick->kind;
    if(kind==81 && (what=='qprv'||what=='qnxt')) { ChartEntry(what=='qprv'?-1:1);return; }
    string text = quick->query->Text();
    if (text.empty()) {
      quick->status->SetText("내용을 입력하세요.");
      return;
    }
    if(kind==192) {
      char *end=nullptr;
      auto n=strtol(text.c_str(),&end,10);
      if(end==text.c_str()||*end||n<1||n>65535){quick->status->SetText("1~65535 사이의 정수");return;}
      CloseQuick();ApplyFormat(62,n);return;
    }
    if(kind>=185 && kind<=187) { InlineControl(kind,text);return; }
    if(kind==184) { Phrase('atrg',text);return; }
    if(kind>=181 && kind<=183) {
      if(text[0]=='#') text.erase(0,1);
      if(text.size()!=6 || text.find_first_not_of("0123456789ABCDEFabcdef")!=string::npos) {
        quick->status->SetText("색을 #RRGGBB 형식으로 입력하세요.");
        return;
      }
      CloseQuick();
      ApplyFormat(36+kind-181,strtol(text.c_str(),nullptr,16));
      return;
    }
    if (kind >= 170 && kind <= 177) {
      char *end;
      double value = strtod(text.c_str(), &end);
      long units = 0;
      if (end != text.c_str() && (!*end || !strcasecmp(end, "pt")) &&
          std::isfinite(value) && value >= (kind == 174 ? -1000 : 0) && value <= 1000) {
        units = std::lround(value * 100);
        if (kind <= 174 || units > 0) {
          CloseQuick();
          ApplyFormat(40 + kind - 170, units);
          return;
        }
      }
      quick->status->SetText(kind == 174 ? "-1000~1000 pt" : kind < 175 ? "0~1000 pt" : "0.01~1000 pt");
      return;
    }
    if (kind >= 162 && kind <= 165) {
      static const int ops[] = {26, 27, 29, 30};
      static const int low[] = {50, -50, 10, -100}, high[] = {200, 50, 250, 100};
      int i = kind - 162;
      char *end;
      auto value = strtol(text.c_str(), &end, 10);
      if (end == text.c_str() || (*end && strcmp(end, "%")) ||
          value < low[i] || value > high[i]) {
        quick->status->SetText("범위 안의 정수로 입력하세요.");
        return;
      }
      CloseQuick();
      ApplyFormat(ops[i], value);
      return;
    }
    if (kind == 150) {
      if (text.size() > 256 || text.find_first_not_of(" ") == string::npos) {
        quick->status->SetText("작성자 이름을 확인하세요.");
        return;
      }
      reviewAuthor = text;
      CloseQuick();
      pageStatus->SetText(("변경 작성자  " + reviewAuthor).c_str());
      return;
    }
    if (kind == 151) {
      char *end = nullptr;
      auto id = strtoul(text.c_str(), &end, 10);
      if (*end || text[0] == '-' || id > 0xffffffffUL) {
        quick->status->SetText("목록의 작성자 번호를 입력하세요.");
        return;
      }
      CloseQuick();
      DecideAuthor(id);
      return;
    }
    if (kind == 120) {
      auto file = protectedPath;
      CloseQuick();
      Load(file, 0, text);
      return;
    }
    if (kind == 121) {
      if (text != quick->replacement->Text()) {
        quick->status->SetText("암호가 일치하지 않습니다.");
        return;
      }
      CloseQuick();
      Save(protectedPath, text);
      return;
    }
    if (kind == 50) {
      char *end;
      long number = strtol(text.c_str(), &end, 10);
      if (*end || number < 1 || number > page->pages) {
        quick->status->SetText("쪽 번호를 확인하세요.");
        return;
      }
      CloseQuick();
      DisplayPage(number - 1);
      return;
    }
    int32 l, r;
    paper->GetSelection(&l, &r);
    if (kind == 101) {
      if (what == 'qprv' || what == 'qnxt') {
        ChooseCandidate(what == 'qprv' ? -1 : 1);
        return;
      }
      CloseQuick();
      ReplaceSelection(text, choiceStart, choiceEnd);
      return;
    }
    if ((kind >= 70 && kind < 100) || kind == 118 || kind == 125 || kind == 126 || kind == 204) {
      ExtraCommand(kind, quickPrefix + text);
      return;
    }
    if (kind == 54 || kind == 61 || kind == 103 || kind == 104) {
      string bytes;
      if (!Snapshot(bytes, true))
        return;
      Job j(bytes, section);
      j.op.kind = kind;
      if (kind == 103) text = quick->SearchPrefix() + text;
      if (kind == 104 && text == "같은 모양") {
        if (!haveBrush) {
          Alert("서식 메뉴에서 모양을 복사한 다음 검색하세요.");
          return;
        }
        j.op.index = brush.para;
      }
      j.op.value = text.data();
      j.op.len = text.size();
      if (!j.Execute()) {
        Alert(j.output);
        return;
      }
      auto &hits = j.items;
      if (hits.empty()) {
        quick->status->SetText("찾는 내용이 없습니다.");
        return;
      }
      int n = hits.size(), i = -1;
      for (int k = 0; k < n; k++) {
        const auto &a = hits[k].op;
        if ((kind < 100 || section == int(a.para)) && cell == (int)a.cell &&
            l == (int)a.a && r == (int)a.b) {
          i = k;
          break;
        }
      }
      if ((kind == 54 || kind == 103) && (what == 'qall' || (what == 'qone' && i >= 0))) {
        Action a;
        a.kind = what == 'qall' ? 56 : 55;
        if (i >= 0)
          a.index = hits[i].op.index;
        if (kind == 103) {
          a.kind = what == 'qall' ? 116 : 117;
          a.index = std::max(i, 0);
        }
        text.push_back(0);
        text += quick->replacement->Text();
        if (ChangeObject(a, text)) {
          char result[80];
          snprintf(result, sizeof result, "%d개 바꿈", what == 'qall' ? n : 1);
          quick->status->SetText(result);
          quick->query->MakeFocus();
        }
        return;
      }
      if (i < 0 && (kind == 103 || kind == 104)) {
        // Continue from the caret, wrapping around the document once.
        bool back = what == 'qprv';
        i = back ? n-1 : 0;
        for (int k=0; k<n; ++k) {
          int pos = back ? n-1-k : k;
          const Action &hit = hits[pos].op;
          bool before = int(hit.para)<section ||
              (int(hit.para)==section && (int(hit.cell)<cell ||
              (int(hit.cell)==cell && int(hit.b)<=l)));
          bool after = int(hit.para)>section ||
              (int(hit.para)==section && (int(hit.cell)>cell ||
              (int(hit.cell)==cell && int(hit.a)>=r)));
          if (back ? before : after) { i = pos; break; }
        }
      } else
        i = what == 'qprv' ? (i < 0 ? n - 1 : (i + n - 1) % n) : (i + 1) % n;
      auto a = hits[i].op;
      if (kind >= 103 && !Jump(a.para))
        return;
      if (!Switch(a.cell))
        return;
      paper->Select(a.a, a.b);
      anchor = a.a;
      DisplayPage(page->index, true);
      if (kind == 61) {
        CloseQuick();
        return;
      }
      char result[80];
      snprintf(result, sizeof result, "%d / %d", i + 1, n);
      quick->status->SetText(result);
      quick->query->MakeFocus();
      return;
    }
    auto a = Insertion(kind);
    if (kind == 62) {
      a.a = a.cell;
      for (int32 i = l; i < r; i++) {
        unsigned char c = paper->Text()[i];
        if (c == '\n') {
          Alert("한 문단 안에서 글자를 선택하세요.");
          return;
        }
        if ((c & 0xc0) != 0x80)
          a.a++;
      }
    }
    if (ChangeObject(a, text))
      CloseQuick();
  }
  void LayoutCommand(uint32 kind, uint32 count = 0) {
    CloseQuick();
    if (!FinishBand())
      return;
    if (cell) {
      Alert("본문에서 위치를 선택하세요.");
      return;
    }
    if (!FinishObject())
      return;
    auto a = Insertion(kind);
    a.a = count;
    ChangeObject(a);
  }

  Page *page;
  Toolbar *toolbar;
  FormatBar *formatBar;
  int32 lastHighlight = 0xffff00;
  void SetPen(int32 color) {
    paper->pen = color;
    paper->MakeFocus();
    DisplayPage(page->index, false, due != 0);
  }
  void Highlight(int32 color) {
    if (paper->pen >= 0 && color < 0) {
      SetPen(-1);
      return;
    }
    if (color >= 0)
      // rHWP treats pure black and white as no character shading.
      lastHighlight = color == 0 ? 0x010101 : color;
    int32 a, b;
    paper->GetSelection(&a, &b);
    if (a == b || paper->pen >= 0)
      SetPen(lastHighlight);
    else
      CommitFormat(19, lastHighlight);
  }
  bool RefreshInput(const string &bytes) {
    Job reload(bytes, section);
    reload.op.kind = 20;
    reload.op.cell = cell;
    if (!reload.Execute()) {
      Alert(reload.output);
      return false;
    }
    int32 a, b;
    paper->GetSelection(&a, &b);
    paper->Apply(reload);
    paper->Select(a, b);
    return true;
  }
  void ApplyFormat(int32 op, int32 value) {
    paper->MakeFocus();
    int32 a = 0, b = 0;
    paper->GetSelection(&a, &b);
    int slot = op==16?0:op==26?1:op==27?2:op==29?3:op==30?4:-1;
    if(slot>=0 && paper->language) {
      if(a!=b) {
        CommitFormat(op | (paper->language<<16),value);
      } else {
        paper->CheckPending(a,b);
        paper->pendingAt=a;
        paper->hasSlot[paper->language-1][slot]=true;
        paper->pendingSlots[paper->language-1][slot]=value;
      }
      return;
    }
    if (((op >= 16 && op <= 21) || (op >= 23 && op <= 38)) && a == b) {
      paper->CheckPending(a, b);
      paper->pendingAt = a;
      if(slot>=0) for(auto &row:paper->hasSlot) row[slot]=false;
      if (op >= 23)
        paper->pendingEffects[op - 23] = value;
      else if (op == 16)
        paper->pendingFont = value;
      else if (op == 17)
        paper->pendingSize = value;
      else
        paper->pendingInk[op - 18] = value;
      DisplayPage(page->index, false, due != 0);
      return;
    }
    CommitFormat(op, value);
  }
  void CommitFormat(int32 op, int32 value) {
    BMessage m('rset');
    m.AddInt32("op", op);
    m.AddInt32("value", value);
    ApplyDocumentFormat(&m);
  }
  BMenuItem *rulerMenu, *codeMenu, *paragraphMenu;

  std::shared_ptr<BandResult> bandResult;
  BandEditor *activeBand = nullptr;
  bool FinishBand(bool cancel = false, bool erase = false) {
    if (!activeBand)
      return true;
    if (!cancel && !activeBand->Apply(erase))
      return false;
    page->band = nullptr;
    paper->MakeFocus();
    activeBand->RemoveSelf();
    delete activeBand;
    activeBand = nullptr;
    for (auto key : {Bold, Italic, Bigger, Smaller})
      toolbar->Find(key)->SetEnabled(true);
    formatBar->Show();
    if (!bandResult->after.empty())
      AcceptFormat(bandResult->before, bandResult->after, false);
    else
      DisplayPage(page->index, false);
    bandResult.reset();
    return true;
  }
  void EditBand(bool header, BMessage *request) {
    if (!FinishBand())
      return;
    if (!page->BodyArea().b) {
      Alert("해당 쪽의 구역을 선택한 후 편집하세요.");
      return;
    }
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    due = 0;
    bandResult = std::make_shared<BandResult>();
    activeBand = new BandEditor(this, page, formatBar->Frame(), header, section,
                                std::move(bytes), path, bandResult);
    for (auto key : {Bold, Italic, Bigger, Smaller})
      toolbar->Find(key)->SetEnabled(false);
    formatBar->Hide();
    page->Parent()->AddChild(activeBand);
    if (!activeBand->Begin()) {
      FinishBand(true);
      return;
    }
    BPoint click;
    page->FocusBand(
        header, request->FindPoint("point", &click) == B_OK ? &click : nullptr);
    pageStatus->SetText(header ? "머리말 편집   ·   본문 클릭 또는 Esc로 완료"
                               : "꼬리말 편집   ·   본문 클릭 또는 Esc로 완료");
  }
  void Numbering() {
    Job j(source, section);
    j.op.kind = 30;
    if (!j.Execute() || j.output.size() != 3) {
      Alert(j.output);
      return;
    }
    (new NumberPanel(this, section, j.output))->Show();
  }
  void ChangeFolio(BMessage *m) {
    int32 a, b, index;
    if (m->FindInt32("a", &a) != B_OK || m->FindInt32("b", &b) != B_OK ||
        m->FindInt32("index", &index) != B_OK)
      return;
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    Job j(bytes, section);
    j.op.kind = 31;
    j.op.a = a;
    j.op.b = b;
    j.op.index = index;
    const char *text;
    if (m->FindString("text", &text) == B_OK) {
      j.op.value = text;
      j.op.len = strlen(text);
    }
    j.hwpx = Ends(path, ".hwpx");
    if (!j.Execute()) {
      Alert(j.output);
      return;
    }
    AcceptFormat(bytes, j.output, false);
  }
  void SetupPage() {
    Job j(source, section);
    j.op.kind = 26;
    if (!j.Execute()) {
      Alert(j.output);
      return;
    }
    PaperValues values{};
    if (j.output.size() != sizeof(values)) {
      Alert("용지 설정을 읽을 수 없습니다.");
      return;
    }
    memcpy(values.data(), j.output.data(), sizeof(values));
    (new PageSetup(this, values, section, total))->Show();
  }
  void ChangePage(BMessage *m) {
    const void *raw;
    ssize_t len;
    bool all;
    if (m->FindData("paper", B_RAW_TYPE, &raw, &len) != B_OK ||
        len != sizeof(PaperValues) || m->FindBool("all", &all) != B_OK)
      return;
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    Job j(bytes, section);
    j.op.kind = 27;
    j.op.value = static_cast<const char *>(raw);
    j.op.len = len;
    j.op.a = all;
    j.hwpx = Ends(path, ".hwpx");
    if (!j.Execute()) {
      Alert(j.output);
      return;
    }
    AcceptFormat(bytes, j.output, true);
  }
  void ApplyDocumentFormat(BMessage *m) {
    int32 op, value, start, end;
    if (m->FindInt32("op", &op) != B_OK ||
        m->FindInt32("value", &value) != B_OK)
      return;
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    paper->GetSelection(&start, &end);
    Job j(bytes, section);
    j.op.kind = 25;
    j.op.cell = cell;
    j.op.para = start;
    j.op.index = end;
    j.op.a = op;
    j.op.b = value;
    j.hwpx = Ends(path, ".hwpx");
    if (!j.Execute()) {
      Alert(j.output);
      return;
    }
    if (((op & 65535) == 16 || op == 17) && !RefreshInput(j.output))
      return;
    AcceptFormat(bytes, j.output, false);
  }
  void AcceptFormat(string &bytes, string &result, bool repaginate) {
    if (bytes != source)
      Remember(source);
    Remember(bytes);
    paper->edits.clear();

    source = std::move(result);
    objectDirty = true;
    paper->dirty = false;
    paper->SetDoesUndo(false);
    paper->SetDoesUndo(true);
    paper->MakeFocus();
    Refresh();
    DisplayPage(page->index, repaginate);
  }
  BStringView *pageStatus;
  string original;
  bool objectDirty = false;
  bigtime_t due = 0;
  int32 cell = 0, anchor = 0, oldA = -1, oldB = -1;
  void Prepare(Job &j, int kind) {
    j.op.kind = kind;
    j.op.cell = cell;
    if (paper->dirty)
      paper->Collect(j);
  }
  class Clock : public BView {
    uint32_t lastRevision = 0;
  public:
    Clock()
        : BView(BRect(0, 0, 1, 1), "timer", B_FOLLOW_NONE, B_PULSE_NEEDED) {}
    void Pulse() override {
      auto w = static_cast<Editor *>(Window());
      if (w->inner)
        return;
      if (w->checkpointDue && system_time() >= w->checkpointDue &&
          !w->page->formula && !w->activeBand)
        w->CommitText();
      if (w->page->formula) {
        w->WatchFormula();
        return;
      }
      if (w->cell) {
        int end = w->page->DragScroll();
        if (end && end != w->blockEnd)
          w->MarkBlock(end);
        if (w->paper->cellBlock)
          return;
      }
      if (w->page->objectId || w->activeBand)
        return;
      int32 a, b;
      w->paper->GetSelection(&a, &b);
      if (w->due) {
        if (system_time() >= w->due)
          w->DisplayPage(w->page->index, true);
      } else if (lastRevision != renku_live_revision()) {
        lastRevision = renku_live_revision();
        w->DisplayPage(w->page->index, false, true);
      } else if (a != w->oldA || b != w->oldB)
        w->DisplayPage(w->page->index, true, false);
    }
  };
  bool Dirty() const { return reviewDirty || objectDirty || paper->dirty; }
  bool Snapshot(string &out, bool interactive) {
    if (!paper->dirty) {
      out = source;
      return true;
    }
    Job j(source, section);
    j.hwpx = Ends(path, ".hwpx");
    j.op.kind = 21;
    j.op.cell = cell;
    paper->Collect(j);
    if (!j.Execute()) {
      if (interactive)
        Alert(j.output);
      else {
        page->Clear();
        pageStatus->SetText("지면 갱신 실패 · 저장 시 오류 확인");
      }
      return false;
    }
    out.swap(j.output);
    return true;
  }
  void DisplayPage(int number, bool follow = false, bool repaint = true,
                   int endpoint = 0) {
    due = 0;
    paper->GetSelection(&oldA, &oldB);
    string snap;
    if (endpoint && !Snapshot(snap, true))
      return;
    Job j(endpoint ? snap : source, section);
    if (endpoint) {
      j.op.kind = 22;
      j.op.cell = endpoint;
    } else
      Prepare(j, 22);
    j.op.a = std::max(0, number);
    j.op.b = (repaint ? 1 : 0) | (follow ? 2 : 0);
    if (codeMenu->IsMarked())
      j.op.b |= 4;
    if (paragraphMenu->IsMarked())
      j.op.b |= 8;
    if (formatBar->NeedFonts())
      j.op.b |= 16;
    paper->CheckPending(oldA, oldB);
    j.op.para = oldA;
    j.op.index = oldB;
    if (oldB == anchor)
      std::swap(j.op.para, j.op.index);
    if (endpoint)
      j.op.para = j.op.index = 0;
    string error;
    if (!page->Preview(j)) {
      pageStatus->SetText(j.output.c_str());
      if (repaint && paper->dirty) {
        string message = j.output + " 동작을 취소하려면 Alt+Z를 누르세요.";
        Alert(message);
      }
      return;
    }
    for (const auto &e : j.items) {
      if (e.op.kind == 52)
        formatBar->Effects(e.op, paper->pendingInk, paper->pen, lastHighlight);
      if (e.op.kind == 51)
        formatBar->AddFont(e.label, e.op.a);
      if (e.op.kind == 50)
        formatBar->Sync(e, paper->pendingFont, paper->pendingSize);
    }
    if (!page->Frame(j, follow, error)) {
      pageStatus->SetText(error.c_str());
      return;
    }
    char label[128];
    snprintf(
        label, sizeof label, "%d / %d 쪽     |     %s    ·    %d자",
        page->index + 1, page->pages, cell ? "표 셀" : "본문",
        (int)std::count_if(paper->Text(), paper->Text() + paper->TextLength(),
                           [](unsigned char c) { return (c & 192) != 128; }));
    toolbar->Find(PageBack)->SetEnabled(page->index > 0);
    toolbar->Find(PageNext)->SetEnabled(page->index + 1 < page->pages);
    pageStatus->SetText(
        paper->pen >= 0 ? "형광펜 켜짐   ·   드래그로 칠하기   ·   Esc로 종료"
                        : label);
    ShowBlock();
  }
  void Vertical(bool down) {
    int32 a, b;
    paper->GetSelection(&a, &b);
    Job j(source, section);
    Prepare(j, 23);
    j.op.index = down ? b : a;
    j.op.b = down;
    if (j.Execute()) {
      anchor = j.styles.at(0).offset;
      paper->Select(anchor, anchor);
    } else {
      char key = down ? B_DOWN_ARROW : B_UP_ARROW;
      paper->InputView::KeyDown(&key, 1);
    }
  }
  bool Switch(int target) {
    if (target == cell)
      return true;
    string bytes;
    if (!Snapshot(bytes, true))
      return false;
    Job j(bytes, section);
    j.op.kind = 20;
    j.op.cell = target;
    if (!j.Execute()) {
      Alert(j.output);
      return false;
    }
    if (paper->dirty) {
      Remember(source);
      source.swap(bytes);
      objectDirty = true;
    }
    if (!cell)
      paper->GetSelection(&bodyPos, &oldB);
    cell = target;
    TableTools();
    paper->inCell = cell != 0;
    paper->Apply(j);
    oldA = oldB = -1;
    anchor = 0;
    Refresh();
    return true;
  }
  void ShowBlock() {
    if (page->block.para < 0)
      return;
    if (!page->spots.empty()) {
      string label = "셀 " + std::to_string(page->spots.size()) +
                     "개 선택  ·  Ctrl+클릭  ·  Esc 해제";
      pageStatus->SetText(label.c_str());
      return;
    }
    const auto &b = page->block;
    char text[200];
    snprintf(text, sizeof text,
             "%d / %d 쪽    |    셀 블록   %d~%d줄   %d~%d칸    ·    Esc 해제",
             page->index + 1, page->pages, b.top, b.bottom, b.left, b.right);
    pageStatus->SetText(text);
  }
  void SelectExtent(uint32 mode) {
    if (!cell)
      return;
    auto b = page->CellRange(cell), t = page->entire;
    if (mode != ColCells) {
      b.left = 1;
      b.right = t.right;
    }
    if (mode != RowCells) {
      b.top = 1;
      b.bottom = t.bottom;
    }
    page->spots.clear();
    if (page->SelectArea(b, b)) {
      blockEnd = cell;
      paper->cellBlock = true;
      paper->MakeEditable(false);
      paper->MakeFocus();
      ShowBlock();
    }
  }
  bool ClipboardBlock(bool write, string &text) {
    if (!be_clipboard->Lock())
      return false;
    if (write)
      be_clipboard->Clear();
    auto data = be_clipboard->Data();
    bool ok = false;
    if (data && write)
      ok = data->AddData("text/plain", B_MIME_TYPE, text.data(), text.size()) ==
               B_OK &&
           be_clipboard->Commit() == B_OK;
    if (data && !write) {
      const void *p;
      ssize_t len;
      if (data->FindData("text/plain", B_MIME_TYPE, &p, &len) == B_OK &&
          len > 0) {
        text.assign((const char *)p, len);
        text.erase(std::remove(text.begin(), text.end(), '\r'), text.end());
        if (!text.empty() && text.back() == '\n')
          text.pop_back();
        ok = true;
      }
    }
    be_clipboard->Unlock();
    return ok;
  }
  void UseBlock(uint32 what) {
    bool horizontal = what == 'xsum' || what == 'xavg' || what == 'xprd';
    bool vertical = what == 'ysum' || what == 'yavg' || what == 'yprd';
    if (!cell || (!horizontal && !vertical && page->block.para < 0)) {
      pageStatus->SetText("먼저 표에서 셀 블록을 선택하세요.");
      return;
    }
    if (!page->spots.empty()) {
      if (what == BlockClear)
        ApplySpots("clear");
      else
        Alert("한 개의 직사각형 블록을 선택하세요.");
      return;
    }
    auto b = page->block;
    if (horizontal || vertical) {
      b = page->CellRange(cell);
      if (b.top != b.bottom || b.left != b.right) {
        Alert("결과를 입력할 빈 단일 셀을 선택하세요.");
        return;
      }
      if (horizontal)
        b.left = 1;
      else
        b.top = 1;
      what = (what == 'xsum' || what == 'ysum')   ? BlockSum
             : (what == 'xavg' || what == 'yavg') ? BlockMean
                                                  : BlockProduct;
    }
    auto op = selectedObject.op;
    op.a = b.top;
    op.b = b.left;
    op.cell = (uint32(b.bottom) << 16) | uint32(b.right);
    if (what == B_PASTE) {
      string text;
      if (ClipboardBlock(false, text)) {
        op.kind = 49;
        ChangeObject(op, text);
      }
      return;
    }
    if (what == BlockClear) {
      op.kind = 48;
      ChangeObject(op);
      return;
    }
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    Job list(bytes, section);
    list.op.kind = 2;
    if (!list.Execute()) {
      Alert(list.output);
      return;
    }
    int cols = b.right - b.left + 1;
    size_t size = size_t(cols) * (b.bottom - b.top + 1);
    if (size > 1000000) {
      Alert("블록이 너무 큽니다.");
      return;
    }
    vector<string> values(size);
    int last = -1;
    for (size_t k = 0; k < list.items.size(); ++k) {
      auto &e = list.items[k];
      auto a = e.op;
      if (a.kind != 4 || int(a.para) != b.para || int(a.index) != b.ctrl ||
          int(a.a) < b.top || int(a.a) > b.bottom || int(a.b) < b.left ||
          int(a.b) > b.right)
        continue;
      auto n = (a.a - b.top) * cols + a.b - b.left;
      values[n] = e.label;
      if (n + 1 == size)
        last = k;
    }
    if (what == B_COPY || what == B_CUT) {
      string text;
      for (size_t k = 0; k < size; k++) {
        if (k)
          text += k % cols ? '\t' : '\n';
        for (auto ch : values[k])
          text += (ch == '\n' || ch == '\t') ? ' ' : ch;
      }
      if (!ClipboardBlock(true, text)) {
        pageStatus->SetText("클립보드에 복사하지 못했습니다.");
        return;
      }
      if (what == B_CUT) {
        op.kind = 48;
        ChangeObject(op);
      }
      return;
    }
    if (last < 0 || !values.back().empty()) {
      Alert("결과를 넣을 빈 셀을 블록의 오른쪽 아래에 포함하세요.");
      return;
    }
    double total = what == BlockProduct ? 1 : 0;
    int count = 0;
    for (auto str : values) {
      if (str.empty())
        continue;
      str.erase(std::remove(str.begin(), str.end(), ','), str.end());
      char *end = nullptr;
      auto number = strtod(str.c_str(), &end);
      if (end == str.c_str() || *end || !std::isfinite(number))
        continue;
      total = what == BlockProduct ? total * number : total + number;
      count++;
    }
    if (!count || !std::isfinite(total)) {
      Alert("계산할 숫자를 확인하세요.");
      return;
    }
    if (what == BlockMean)
      total /= count;
    char result[64];
    snprintf(result, sizeof result, "%.14g", total);
    ChangeObject(list.items[last].op, result);
  }
  void TableCommand(uint32 kind, int mode = 0) {
    if (!cell) {
      pageStatus->SetText("먼저 표 셀을 선택하세요.");
      return;
    }
    auto op = selectedObject.op;
    op.kind = kind;
    if (kind == 47)
      op.a = mode;
    ChangeObject(op);
  }
  void ClearBlock() {
    page->spots.clear();
    page->drawingTool = 0;
    if (page->block.para < 0)
      return;
    page->block = {};
    paper->cellBlock = false;
    paper->MakeEditable(true);
    page->Invalidate();
    pageStatus->SetText("표 셀  ·  Tab 다음 셀  ·  Esc 본문");
  }
  void ChangeCells(uint32 action) {
    if (!page->spots.empty()) {
      Alert("한 개의 직사각형 블록을 선택하세요.");
      return;
    }
    if (!objectTools || !cell || selectedObject.op.kind != 4)
      return;
    auto b = page->block.para >= 0 ? page->block : page->CellRange(cell);
    auto op = selectedObject.op;
    if (b.para != int(op.para) || b.ctrl != int(op.index))
      return;
    op.kind = action == EqualW         ? 41
              : action == EqualH       ? 42
              : action == MergeCells   ? 37
              : action == UnmergeCells ? 38
                                       : 39;
    op.a = b.top;
    op.b = b.left;
    op.cell = (uint32(b.bottom) << 16) | uint32(b.right);
    string sizes =
        string(objectTools->rows->Text()) + " " + objectTools->cols->Text();
    ChangeObject(op, sizes);
  }
  bool ExtendBlock(int32 x, int32 y) {
    int target = page->CellAt(x, y);
    if (!target || !cell)
      return false;
    if (target == cell && page->block.para < 0)
      return false;
    return MarkBlock(target);
  }
  int blockEnd = 0;
  bool MarkBlock(int target) {
    if (!cell || !page->SelectBlock(cell, target))
      return false;
    page->spots.clear();
    blockEnd = target;
    paper->cellBlock = true;
    paper->MakeEditable(false);
    ShowBlock();
    return true;
  }
  void Hit(BMessage *msg) {
    int32 x, y, phase;
    if (msg->FindInt32("x", &x) != B_OK || msg->FindInt32("y", &y) != B_OK ||
        msg->FindInt32("phase", &phase) != B_OK)
      return;
    if (phase == 4 && cell) {
      ToggleSpot(page->CellAt(x, y));
      return;
    }
    if (phase == 4)
      phase = 0;
    if (phase == 0 || phase == 2)
      ClearBlock();
    else if (ExtendBlock(x, y) || page->block.para >= 0)
      return;
    Job j(source, section);
    Prepare(j, 24);
    j.op.a = page->index;
    j.op.para = x;
    j.op.index = y;
    if (!j.Execute()) {
      pageStatus->SetText(j.output.c_str());
      return;
    }
    auto hit = j.styles.at(0);
    if (phase == 3 && cell != hit.size)
      return;
    if (hit.size < 0) {
      if (phase != 3 && Switch(0))
        Manage(-hit.size, x, y);
      return;
    }
    if (cell != hit.size) {
      if (!Switch(hit.size))
        return;
      phase = 0;
    }
    int32 pos = hit.offset;
    if (phase == 2) {
      const char *t = paper->Text();
      anchor = pos;
      while (anchor > 0 && (unsigned char)t[anchor - 1] > 32)
        --anchor;
      while (pos < paper->TextLength() && (unsigned char)t[pos] > 32)
        ++pos;
    } else if (phase == 0)
      anchor = pos;
    anchor = std::clamp<int32>(anchor, 0, paper->TextLength());
    paper->Select(std::min(anchor, pos), std::max(anchor, pos));
    paper->MakeFocus();
  }
  int32 bodyPos = 0;
  void MoveCell(int step) {
    if (page->block.para >= 0) {
      ClearBlock();
      if (!step)
        return;
    }
    if (!cell)
      return;
    if (step) {
      Job list(source, section);
      list.op.kind = 2;
      if (!list.Execute())
        return;
      size_t current = cell - 3, next = current + step;
      if (current >= list.items.size() || next >= list.items.size())
        return;
      auto a = list.items[current].op, b = list.items[next].op;
      if (b.kind == 4 && b.para == a.para && b.index == a.index)
        Switch(cell + step);
    } else if (Switch(0)) {
      paper->Select(bodyPos, bodyPos);
    }
  }
  ObjectTools *objectTools = nullptr;
  BFilePanel *picturePanel = nullptr;
  Entry selectedObject;
  string equationBase, lastScript;
  uint32 lastSize = 0;
  bigtime_t previewDue = 0;
  bool replacing = false;

  void CloseTools() {
    ClearBlock();
    if (!objectTools)
      return;
    if (page->formula) {
      page->formula->RemoveSelf();
      delete page->formula;
      page->formula = nullptr;
      page->operand = {};
      scriptPrefix.clear();
      scriptSuffix.clear();
      paintedScript.clear();
    }
    if (selectedObject.op.kind == 4) {
      page->grid.clear();
      page->entire = {};
      toolbar->Show();
    } else
      formatBar->Show();
    objectTools->RemoveSelf();
    delete objectTools;
    objectTools = nullptr;
    paper->pictureSelected = false;
    paper->MakeEditable(true);
    page->objectId = 0;
    page->selection.clear();
    page->selectedCells.clear();
    selectedObject = {};
    equationBase.clear();
    previewDue = 0;
    paper->MakeFocus();
    page->Invalidate();
  }
  void ShowTools(Entry e, int id) {
    CloseTools();
    selectedObject = e;
    bool table = e.op.kind == 4;
    BView *bar =
        table ? static_cast<BView *>(toolbar) : static_cast<BView *>(formatBar);
    bar->Hide();
    objectTools = new ObjectTools(bar->Frame(), e.op);
    bar->Parent()->AddChild(objectTools);
    if (!table) {
      page->objectId = id;
      if (e.op.kind == 6) page->selection.push_back(id);
      paper->pictureSelected = e.op.kind == 6;
      paper->MakeEditable(false);
      due = 0;
    }
    paper->MakeFocus();
    page->Invalidate();
  }
  bool Lookup(int id, Entry &e) {
    Job list(source, section);
    list.op.kind = 2;
    if (!list.Execute() || id < 3 || size_t(id - 3) >= list.items.size())
      return false;
    e = list.items[id - 3];
    return true;
  }
  void TableTools() {
    if (!cell) {
      CloseTools();
      return;
    }
    Job list(source, section);
    list.op.kind = 40;
    if (list.Execute() && cell >= 3 && size_t(cell - 3) < list.items.size()) {
      auto entry = list.items[cell - 3];
      ShowTools(entry, cell);
      page->SetTable(list.items, entry.op);
    }
  }
  Action Insertion(uint32 kind) {
    Action here;
    here.kind = kind;
    int32 start, end;
    paper->GetSelection(&start, &end);
    auto text = (const unsigned char *)paper->Text();
    for (int32 i = 0; i < start; i++) {
      if (text[i] == '\n') {
        here.para++;
        here.cell = 0;
      } else if ((text[i] & 0xc0) != 0x80)
        here.cell++;
    }
    return here;
  }
  void Manage(int id, int32 x = -1, int32 y = -1) {
    if (paper->pen >= 0)
      SetPen(-1);
    if (!id) {
      pageStatus->SetText("이 쪽에 편집할 개체가 없습니다.");
      return;
    }
    Entry e;
    if (!Lookup(id, e))
      return;
    if (e.op.kind == 4) {
      if (Switch(id)) {
        paper->Select(0, 0);
        paper->MakeFocus();
        DisplayPage(page->index, true);
      }
    } else if (e.op.kind == 5) {
      e.op.kind = 15;
      BeginFormula(e, id, x, y);
    } else if (e.op.kind == 6)
      ShowTools(e, id);
  }
  string scriptPrefix, scriptSuffix, paintedScript, initialPart;
  string FormulaScript() const {
    auto input = page->formula;
    if (!page->operand.kind)
      return input->Text();
    if (!page->operand.grouped && initialPart != input->Text())
      return scriptPrefix + "{" + input->Text() + "}" + scriptSuffix;
    return scriptPrefix + input->Text() + scriptSuffix;
  }
  void SelectOperand(const string &script, Page::Operand part) {
    if (part.from < 0 || part.from > part.to || size_t(part.to) > script.size())
      return;
    if (page->formula) {
      page->formula->RemoveSelf();
      delete page->formula;
    }
    auto &field = page->formula;
    page->operand = part;
    page->partStart = page->partEnd = -1;
    auto hint = objectTools->hint;
    if (part.kind) {
      scriptPrefix = script.substr(0, part.from);
      scriptSuffix = script.substr(part.to);
      initialPart = script.substr(part.from, part.to - part.from);
      field = new FormulaInput(initialPart);
      field->part = true;
      float s = objectTools->RowScale();
      field->MoveTo(600 * s, Ui(5));
      field->ResizeTo(359 * s, Ui(28));
      field->SetTextRect(BRect(6, 4, 353 * s, Ui(27)));
      hint->ResizeTo(86 * s, Ui(30));
      static const char *names[] = {
          "분자",    "분모",      "근호 안", "근지수",  "밑",      "아래 첨자",
          "위 첨자", "행렬 원소", "위 항",   "아래 항", "괄호 안", "수식 행"};
      hint->SetText(names[part.kind - 63]);
      objectTools->AddChild(field);
      field->SetToolTip("Tab  요소 전환   Enter  적용   Esc  취소");
    } else {
      field = new FormulaInput(script);
      hint->ResizeTo(460 * objectTools->RowScale(), Ui(30));
      hint->SetText("수식 요소 클릭     Enter  적용     Esc  취소");
      page->AddChild(field);
    }
    field->MakeFocus();
    field->SelectAll();
    previewDue = 0;
    lastScript = script;
    paintedScript = script;
    page->Invalidate();
  }
  bool ChooseOperand(int32 x, int32 y) {
    if (!page->formula)
      return false;
    auto part = page->Part(page->objectId, x, y, -1, modifiers() & B_SHIFT_KEY);
    if (!part.kind)
      return false;
    if (FormulaScript() != paintedScript || previewDue) {
      previewDue = 0;
      PreviewFormula();
      if (FormulaScript() != paintedScript)
        return true;
      part = page->Part(page->objectId, x, y, -1, modifiers() & B_SHIFT_KEY);
      if (!part.kind)
        return true;
    }
    SelectOperand(paintedScript, part);
    return true;
  }
  void NextOperand() {
    if (!page->formula || !page->operand.kind)
      return;
    if (FormulaScript() != paintedScript || previewDue) {
      previewDue = 0;
      PreviewFormula();
    }
    if (FormulaScript() != paintedScript)
      return;
    auto a = page->operand;
    auto current = page->Part(page->objectId, 0, 0, a.from);
    if (!current.kind)
      return;
    auto other = page->NextPart(current);
    if (other.kind)
      SelectOperand(paintedScript, other);
  }
  void BeginFormula(Entry e, int id, int32 x = -1, int32 y = -1) {
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    ShowTools(e, id);
    equationBase.swap(bytes);
    SelectOperand(e.label, page->Part(id, x, y, -1, modifiers() & B_SHIFT_KEY));
    lastSize = e.op.a;
    if (e.op.kind == 5)
      PreviewFormula();
  }
  uint32 FormulaSize() {
    double size = atof(objectTools->width->Text());
    return size >= 1 && size <= 200 ? lround(size * 100) : 0;
  }
  void WatchFormula() {
    if (page->operand.kind) {
      int32 a, b;
      page->formula->GetSelection(&a, &b);
      if (a != page->partStart || b != page->partEnd) {
        page->partStart = a;
        page->partEnd = b;
        page->Invalidate();
      }
    }
    auto script = FormulaScript();
    if (lastScript != script || lastSize != FormulaSize()) {
      lastScript = script;
      lastSize = FormulaSize();
      previewDue = system_time() + 110000;
    }
    if (previewDue && system_time() >= previewDue) {
      previewDue = 0;
      PreviewFormula();
    }
  }
  void PreviewFormula() {
    Action op = selectedObject.op;
    op.a = FormulaSize();
    if (!op.a || !page->formula->TextLength())
      return;
    Job j(equationBase, section);
    j.op = op;
    string script = FormulaScript();
    j.op.value = script.data();
    j.op.len = script.size();
    j.hwpx = Ends(path, ".hwpx");
    if (!j.Execute()) {
      pageStatus->SetText(j.output.c_str());
      return;
    }
    if (op.kind == 5 && !j.items.empty())
      page->objectId = j.items.front().op.b;
    Job frame(j.output, section);
    frame.op.kind = 22;
    frame.op.a = page->index;
    frame.op.b = 1 | (codeMenu->IsMarked() ? 4 : 0) |
                 (paragraphMenu->IsMarked() ? 8 : 0);
    string error;
    if (!page->Preview(frame))
      pageStatus->SetText(frame.output.c_str());
    else if (!page->Frame(frame, false, error))
      pageStatus->SetText(error.c_str());
    else {
      if (page->operand.kind)
        page->operand.from =
            scriptPrefix.size() +
            (!page->operand.grouped && initialPart != page->formula->Text());
      if (page->operand.kind)
        page->operand.to = page->operand.from + page->formula->TextLength();
      paintedScript = script;
      pageStatus->SetText(page->operand.kind
                              ? "Tab  요소 전환   ·   Enter 적용   ·   Esc 취소"
                              : "수식 편집 중   ·   Enter 적용   ·   Esc 취소");
    }
  }
  bool FinishObject(bool cancel = false) {
    if (!objectTools)
      return true;
    if (cell) {
      ClearBlock();
      MoveCell(0);
      if (!cell)
        DisplayPage(page->index, false, false);
      return !cell;
    }
    if (page->formula) {
      auto a = selectedObject.op;
      auto size = FormulaSize();
      string script = FormulaScript();
      if (!cancel && page->operand.kind &&
          string(page->formula->Text()).find_first_not_of(" \t\r\n") ==
              string::npos) {
        pageStatus->SetText("수식 요소를 입력하세요. Esc로 편집을 취소합니다.");
        page->formula->MakeFocus();
        return false;
      }
      if (!cancel &&
          (a.kind == 5 || a.a != size || script != selectedObject.label)) {
        a.a = size;
        return ChangeObject(a, script);
      }
      CloseTools();
      DisplayPage(page->index);
    } else
      CloseTools();
    return true;
  }
  void PickImage(bool replace) {
    if (picturePanel->IsShowing())
      return;
    replacing = replace;
    picturePanel->Show();
  }
  void InsertPicture(entry_ref ref) {
    if (activeBand)
      return;
    if (replacing && selectedObject.op.kind != 6)
      return;
    if (!replacing && !FinishObject())
      return;
    string data;
    if (!Read(BPath(&ref).Path(), data)) {
      Alert("그림 파일을 읽을 수 없습니다.");
      return;
    }
    auto a = replacing ? selectedObject.op : Insertion(6);
    if (replacing)
      a.kind = 16;
    if (replacing && page->selection.size() > 1) ChangeGroup(a, 18, data);
    else ChangeObject(a, data);
  }
  void ToggleObject(int id) {
    if (cell || page->formula || activeBand) return;
    Job list(source, section);
    list.op.kind = 2;
    if (!list.Execute() || id < 3 || size_t(id - 3) >= list.items.size()) return;
    auto a = list.items[id - 3].op;
    if (a.kind == 4) {
      while (id > 3 && list.items[id - 3].op.kind == 4) --id;
      a = list.items[id - 3].op;
    }
    if (a.kind < 3 || a.kind > 6 || a.kind == 4) return;
    auto ids = page->selection;
    auto it = std::find(ids.begin(), ids.end(), uint32(id));
    if (it == ids.end()) ids.push_back(id);
    else ids.erase(it);
    if (ids.empty()) { CloseTools(); return; }
    if (ids.size() > 256) { Alert("한 번에 256개까지 선택할 수 있습니다."); return; }
    bool images = true;
    for (auto n : ids) {
      if (n < 3 || n - 3 >= list.items.size()) return;
      if (list.items[n-3].op.kind != 6) images = false;
    }
    auto entry = list.items[ids.front()-3];
    if (!images) { entry.op.kind = 66; entry.op.a = ids.size(); }
    ShowTools(entry, ids.front());
    page->selection = ids;
    paper->pictureSelected = true;
    for (auto n : ids) {
      if (list.items[n-3].op.kind == 3)
        for (size_t k = n - 2; k < list.items.size() && list.items[k].op.kind == 4; ++k)
          page->selectedCells.push_back(k + 3);
    }
    page->Invalidate();
  }
  void ChangeGroup(Action a, uint32 kind, const string &data = {}) {
    a.kind = kind;
    a.para = page->selection.size();
    string payload;
    for (uint32 id : page->selection)
      for (int shift = 0; shift < 32; shift += 8)
        payload.push_back(char(id >> shift));
    payload += data;
    ChangeObject(a, payload);
  }
  void ResizeObject(BMessage *m) {
    int32 id, dx, dy, grip, x, y;
    if (m->FindInt32("id", &id) != B_OK ||
        m->FindInt32("grip", &grip) != B_OK ||
        m->FindInt32("dx", &dx) != B_OK || m->FindInt32("dy", &dy) != B_OK ||
        m->FindInt32("x", &x) != B_OK || m->FindInt32("y", &y) != B_OK)
      return;
    Entry e;
    if (!Lookup(id, e))
      return;
    auto a = e.op;
    if (grip == 4 && selectedObject.op.kind == 66 && page->SelectedObject(id)) {
      a.cell = page->index; a.a = x; a.b = y;
      ChangeGroup(a, 19);
      return;
    }
    if (a.kind == 4) {
      a.kind = 35;
      a.a = grip == 1 ? dx : dy;
      a.b = grip;
    } else if (a.kind == 6 && page->SelectedObject(id)) {
      if (grip == 4) {
        a.kind = 36;
        a.cell = page->index;
        a.a = x;
        a.b = y;
        if (page->selection.size() > 1) {
          ChangeGroup(a, 19);
          return;
        }
      } else {
        a.kind = 17;
        a.a = std::max<int32>(75, int(a.a) + dx);
        a.b = std::max<int32>(75, int(a.b) + dy);
      }
    } else
      return;
    ChangeObject(a);
  }
  bool ChangeObject(Action op, const string &value = {}) {
    string bytes;
    if (!Snapshot(bytes, true))
      return false;
    Job j(bytes, section);
    j.op = op;
    j.op.value = value.data();
    j.op.len = value.size();
    j.hwpx = Ends(path, ".hwpx");
    if (!j.Execute()) {
      Alert(j.output);
      return false;
    }
    if(op.kind>=185 && op.kind<=189) {
      if(!RefreshInput(j.output)) return false;
      auto pos=std::min(int32(op.a),paper->TextLength());
      paper->Select(pos,pos);
      AcceptFormat(bytes,j.output,true);
      return true;
    }
    int destination = section + (op.kind == 89 ? 1 : op.kind == 90 ? -1 : 0);
    Job reload(j.output, destination);
    if (!reload.Execute()) {
      Alert(reload.output);
      return false;
    }
    int32 pos, end;
    paper->GetSelection(&pos, &end);
    if (cell)
      pos = bodyPos;
    CloseTools();
    if (bytes != source)
      Remember(source);
    Remember(bytes);
    section = destination;
    total = abs(reload.sections);
    objectDirty = true;
    source = std::move(j.output);
    objects = reload.sections < 0;
    cell = anchor = 0;
    paper->inCell = false;
    paper->Apply(reload);
    if (op.kind == 109)
      pos = op.para;
    if (op.kind == 89)
      pos = 0;
    pos = std::min(pos, paper->TextLength());
    if (op.kind == 51 || op.kind == 52)
      ++pos;
    paper->Select(pos, pos);
    paper->MakeFocus();
    Refresh();
    if ((op.kind == 3 || op.kind == 6) && !j.items.empty())
      Manage(j.items.front().op.b);
    else if ((op.kind >= 37 && op.kind <= 49 && op.kind != 47) ||
             op.kind == 16 || op.kind == 17 || op.kind == 35 || op.kind == 65 ||
             (op.kind >= 70 && op.kind <= 77) || op.kind == 82 || op.kind == 204 || (op.kind == 207 && op.cell) ||
             (op.kind >= 7 && op.kind <= 10)) {
      Job list(source, section);
      list.op.kind = 2;
      int match = 0;
      if (list.Execute()) {
        uint32 row = op.a, col = op.b;
        if (op.kind == 204 && value == "transpose") std::swap(row, col);
        for (size_t i = 0; i < list.items.size(); ++i) {
          auto a = list.items[i].op;
          if (a.para != op.para)
            continue;
          if (a.index != op.index)
            continue;
          if (a.kind == 3) {
            row = std::min<uint32>(row, a.a);
            col = std::min<uint32>(col, a.b);
          }
          if (a.kind == 6 ||
              (a.kind == 4 && (op.kind == 207 ? a.cell + 1 == op.cell : op.kind == 35 ? a.cell == op.cell
                                             : (a.a == row && a.b == col))))
            match = i + 3;
        }
      }
      if (match)
        Manage(match);
    }
    DisplayPage(page->index, op.kind == 3 || op.kind == 51 || op.kind == 52 ||
                                 op.kind == 89 || op.kind == 90);
    return true;
  }
  Paper *paper;
  BButton *previous, *next;
  BStringView *status;
  BFilePanel *passwordSave, *passwordPanel, *openPanel, *savePanel, *pdfPanel;
  string path, source;
  int section = 0, total = 1;
  bool objects = false;
  void Refresh() {
    // Deskbar uses the window title verbatim in its window list.
    const auto slash = path.find_last_of('/');
    string title = path.empty() ? "RenkuHWP" : path.substr(slash + 1);
    if (title != Title())
      SetTitle(title.c_str());
    string state = Dirty() ? "수정 중" : "지면 편집";
    if (!documentPassword.empty())
      state += "   ·   암호";
    if (tracking)
      state += "   ·   변경 추적";
    char info[256];
    snprintf(info, sizeof info, "%s   |   구역 %d / %d   |   %s",
             Ends(path, ".hwpx") ? "HWPX" : "HWP", section + 1, total,
             state.c_str());
    const char *hint = "셀 클릭으로 입력   그림·수식 클릭으로 편집";
    string label(info);
    if (objects) {
      string full = label + "   ·   " + hint;
      if (status->StringWidth(full.c_str()) <= status->Bounds().Width())
        label = full;
    }
    status->SetToolTip(objects ? hint : nullptr);
    previous->SetEnabled(section > 0);
    next->SetEnabled(section + 1 < total);
    status->SetText(label.c_str());
  }
  bool Discard() {
    return !Dirty() ||
           (new BAlert("RenkuHWP", "저장하지 않은 변경 사항을 버리시겠습니까?",
                       "취소", "버리기", nullptr, B_WIDTH_AS_USUAL,
                       B_WARNING_ALERT))
                   ->Go() == 1;
  }
  string documentPassword, protectedPath, protectedOriginal;

  void Load(const string &file, int s = 0, const string &password = {}) {
    if (Ends(file, ".ttf") || Ends(file, ".otf") || Ends(file, ".ttc") || Ends(file, ".hft") || Ends(file, ".rhf")) {
      string font;
      if (!Read(file, font) || font.empty() || font.size() > 64*1024*1024) {
        Alert("글꼴을 읽을 수 없습니다. 최대 크기는 64 MiB입니다.");
        return;
      }
      if ((new BAlert("글꼴 추가", "현재 사용자의 글꼴 폴더에 추가할까요? 사용 권한이 있는 글꼴만 추가하세요.", "취소", "추가"))->Go() != 1)
        return;
      Job install(font, 0);
      install.op.kind = 161;
      install.Execute();
      Alert(install.output);
      return;
    }
    if (Ends(file,".rhc")) {
      CharacterProfile::Install(file);
      return;
    }
    if (!Discard())
      return;
    string bytes;
    if (!file.empty() && !Read(file, bytes)) {
      Alert("문서를 읽을 수 없습니다. 최대 크기는 128 MiB입니다.");
      return;
    }
    string disk;
    Job history(bytes, 0);
    history.op.kind = 122;
    history.op.value = password.data();
    history.op.len = password.size();
    if (!history.Execute()) {
      Alert(history.output);
      return;
    }
    bool reviewed = !history.output.empty();
    if (reviewed) {
      disk.swap(bytes);
      bytes.swap(history.output);
    } else if (!password.empty()) {
      Job unlock(bytes, 0);
      unlock.op.kind = 120;
      unlock.hwpx = Ends(file, ".hwpx");
      unlock.op.value = password.data();
      unlock.op.len = password.size();
      if (!unlock.Execute()) {
        Alert(unlock.output);
        return;
      }
      disk.swap(bytes);
      bytes.swap(unlock.output);
    }
    Job job(bytes, s);
    if (!job.Execute()) {
      Alert(job.output);
      return;
    }
    documentPassword = password;

    reviewSource = reviewed && password.empty() ? disk : string{};
    protectedOriginal = std::move(disk);
    past.clear();
    future.clear();
    checkpointDue = 0;
    baseline = {};
    reviewDirty = haveBrush = false;
    tracking = haveBaseline = reviewed;
    trackingMenu->SetMarked(tracking);
    if (reviewed) {
      baseline = {history.items.empty() ? bytes : history.items.front().label, 0, 0};
      for (auto &item : history.items)
        Push(past, {std::move(item.label), 0, 0});
    }
    copiedRange.clear();
    copiedSource.clear();
    path = file;
    source.swap(bytes);
    original = source;
    objectDirty = false;
    section = s;
    total = abs(job.sections);
    objects = job.sections < 0;
    cell = anchor = 0;
    paper->inCell = false;
    paper->Apply(job);
    paper->pen = -1;
    page->Reset();
    toolbar->Find(PageZoom)->SetLabel("쪽 맞춤");
    DisplayPage(0);
    Refresh();
  }
  void ExportPDF(string file) {
    if (!Ends(file, ".pdf"))
      file += ".pdf";
    if (file == path) {
      Alert("원본과 다른 경로를 선택하세요.");
      return;
    }
    if (access(file.c_str(), F_OK) == 0 &&
        (new BAlert("PDF", "기존 PDF를 교체하시겠습니까?", "취소", "교체"))
                ->Go() != 1)
      return;
    string bytes;
    if (!Snapshot(bytes, true))
      return;
    Job j(bytes, section);
    j.op.kind = 13;
    if (!j.Execute()) {
      Alert(j.output);
      return;
    }
    if (!documentPassword.empty() &&
        (new BAlert("RenkuHWP",
                    "내보내는 PDF에는 문서 암호가 적용되지 않습니다.", "취소",
                    "내보내기"))
                ->Go() != 1)
      return;
    if (!Write(file, j.output)) {
      Alert("PDF 저장에 실패했습니다.");
      return;
    }
    pageStatus->SetText("PDF 저장 완료");
  }
  void Save(string file, const string &password = {}) {
    const string &key = password.empty() ? documentPassword : password;
    if (!Ends(file, ".hwp") && !Ends(file, ".hwpx"))
      file += ".hwp";
    if (file == path) {
      string current;
      if (!Read(file, current) ||
          current !=
              (protectedOriginal.empty() ? original : protectedOriginal)) {
        Alert("원본이 변경되었습니다. 다른 이름으로 저장하세요.");
        return;
      }
    } else if (access(file.c_str(), F_OK) == 0 &&
               (new BAlert("RenkuHWP", "기존 파일을 교체하시겠습니까?", "취소",
                           "교체"))
                       ->Go() != 1)
      return;
    Job j(source, section);
    j.op.kind = 21;
    j.op.cell = cell;
    paper->Collect(j);
    j.hwpx = Ends(file, ".hwpx");
    // Do not reserialize already validated, unchanged document data.
    if (!source.empty() && !paper->dirty && Ends(path, ".hwpx") == j.hwpx) {
      if (file == path && !Dirty() && password.empty())
        return;
      j.output = source;
    } else if (!j.Execute()) {
      Alert(j.output);
      return;
    }
    if (file != path) {
      Job update(j.output, section);
      string name = BPath(file.c_str()).Leaf();
      update.op.kind = 33;
      update.op.value = name.data();
      update.op.len = name.size();
      update.hwpx = j.hwpx;
      if (!update.Execute()) {
        Alert(update.output);
        return;
      }
      if (!update.output.empty())
        j.output.swap(update.output);
    }
    Job links(j.output, section);
    links.op.kind = 124;
    links.hwpx = j.hwpx;
    if (!links.Execute()) {
      Alert(links.output);
      return;
    }
    bool updatedLinks = !links.output.empty();
    if (updatedLinks)
      j.output.swap(links.output);
    string onDisk;
    if (!key.empty()) {
      Job encrypt(j.output, 0);
      encrypt.op.kind = 121;
      encrypt.hwpx = j.hwpx;
      encrypt.op.value = key.data();
      encrypt.op.len = key.size();
      if (!encrypt.Execute()) {
        Alert(encrypt.output);
        return;
      }
      onDisk = std::move(encrypt.output);
    }
    if (tracking) {
      if (key.empty())
        onDisk = j.output;
      if (!PackReview(onDisk, key, j.hwpx, j.output))
        return;
    }
    if (!Write(file, onDisk.empty() ? j.output : onDisk)) {
      Alert("저장하지 못했습니다. 경로와 디스크 공간을 확인하세요.");
      return;
    }
    if (paper->dirty)
      Remember(source);
    reviewDirty = false;
    if (!password.empty())
      documentPassword = password;
    reviewSource = tracking && key.empty() ? onDisk : string{};
    protectedOriginal = std::move(onDisk);

    path = file;
    source.swap(j.output);
    original = source;
    objectDirty = false;
    paper->dirty = false;
    paper->edits.clear();
    if (updatedLinks && !cell) {
      Job reload(source, section);
      int32 l, h;
      paper->GetSelection(&l, &h);
      if (reload.Execute()) {
        paper->Apply(reload);
        paper->Select(std::min(l, paper->TextLength()), std::min(h, paper->TextLength()));
      }
    }
    DisplayPage(page->index);
    Refresh();
  }

public:
  Editor()
      : BWindow(BRect(32, 52, 1248, 826), "RenkuHWP", B_TITLED_WINDOW,
                B_QUIT_ON_WINDOW_CLOSE) {
    BRect screen = BScreen(this).Frame();
    SetSizeLimits(1010, 8192, 525, 8192);
    MoveTo(32, Ui(52));
    ResizeTo(std::clamp(screen.Width() - 100, 1010.f, Ui(1216)),
             std::clamp(screen.Height() - Ui(112), 525.f, Ui(774)));
    auto bar = new BMenuBar(Bounds(), "menu");
    AddChild(bar);
    auto file = new BMenu("파일");
    bar->AddItem(file);
    auto edit = new BMenu("편집");
    bar->AddItem(edit);
    auto format = new BMenu("서식");
    bar->AddItem(format);
    auto view = new BMenu("보기");
    bar->AddItem(view);
    view->AddItem(rulerMenu = new BMenuItem("눈금자", new BMessage('rvis'), 'R',
                                            B_SHIFT_KEY));
    rulerMenu->SetMarked(true);
    view->AddItem(codeMenu = new BMenuItem("조판 부호", new BMessage('cvis'),
                                           'G', B_SHIFT_KEY));
    view->AddItem(paragraphMenu = new BMenuItem(
                      "문단 부호", new BMessage('pvis'), '7', B_SHIFT_KEY));
    auto add = [](BMenu *m, const char *name, uint32 code, char key = 0,
                  uint32 mods = 0) {
      m->AddItem(new BMenuItem(name, new BMessage(code), key, mods));
    };
    add(file, "새 문서", NewDoc, 'N');
    add(file, "열기…", OpenDoc, 'O');
    add(file, "저장", SaveDoc, 'S');
    add(file, "다른 이름으로 저장…", SaveAs, 'S', B_SHIFT_KEY);
    add(file, "PDF로 내보내기…", Export, 'P', B_SHIFT_KEY);
    auto stats = new BMessage('more');
    stats->AddInt32("kind",206);
    stats->AddString("value","");
    stats->AddString("label","");
    file->AddItem(new BMenuItem("문서 통계…",stats));
    add(file, "편집 용지…", 'pgdf', 'L', B_SHIFT_KEY);
    add(file, "인쇄…", Print, 'P');
    add(file, "암호 문서 열기…", 'pwop');
    add(file, "암호 지정 후 다른 이름으로 저장…", 'pwsw');
    auto input = new BMenu("입력");
    bar->AddItem(input);
    add(input, "오늘 날짜", 'xday');
    add(input, "현재 시각", 'xtim');
    add(input,"문자표…    Ctrl+F10",'char');
    auto composeMenu = new BMenu("덧말·글자 겹치기");
    input->AddItem(composeMenu);
    auto composeItem=[](BMenu *menu,const char *label,int kind,int shape=0,int stack=0) {
      auto msg=new BMessage('cp39');
      msg->AddInt32("kind",kind);
      msg->AddInt32("shape",shape);
      msg->AddInt32("stack",stack);
      menu->AddItem(new BMenuItem(label,msg));
    };
    composeItem(composeMenu,"위에 덧말 넣기·고치기…",185);
    composeItem(composeMenu,"아래에 덧말 넣기·고치기…",186);
    composeItem(composeMenu,"글자끼리 겹치기…",187,0,1);
    for(int stack=0;stack<=1;stack++) {
      auto shapes=new BMenu(stack?"모양 안에 포개기":"모양 안에 펼치기");
      composeMenu->AddItem(shapes);
      int shape=1;
      for(auto label:{"◯   원","●   검은 원","□   네모","■   검은 네모","△   세모","▲   검은 세모","☼   해","◇   마름모","◆   검은 마름모","▢   둥근 네모","♲   재활용 1","♺   재활용 2","♻   재활용 3"})
        composeItem(shapes,label,187,shape++,stack);
    }
    composeMenu->AddSeparatorItem();
    composeItem(composeMenu,"일반 글자로 풀기",188);
    composeItem(composeMenu,"내용까지 지우기…",189);
    autoTextMenu=new BMenu("상용구");
    input->AddItem(autoTextMenu);
    RefreshPhrases();
    auto special = new BMenu("기호 빠른 입력");
    input->AddItem(special);
    for (auto group : {"기호", "수학", "화살표", "원 문자"}) {
      auto menu = new BMenu(group);
      special->AddItem(menu);
      string chars = string(group) == "기호"     ? "※·○●□■△▲☆★◇◆◎☎☞✓"
                     : string(group) == "수학"   ? "±×÷≠≈≤≥∞∑√∫∂π㏒℃°"
                     : string(group) == "화살표" ? "←↑→↓↔↕⇒⇔↗↘↙↖"
                                                 : "①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮";
      for (size_t i = 0; i < chars.size();) {
        size_t end = i + 1;
        while (end < chars.size() && (chars[end] & 0xc0) == 0x80)
          end++;
        auto symbol = chars.substr(i, end - i);
        auto message = new BMessage('xsym');
        message->AddString("symbol", symbol.c_str());
        menu->AddItem(new BMenuItem(symbol.c_str(), message));
        i = end;
      }
    }
    add(input, "각주 넣기…", 'qn57');
    add(input, "미주 넣기…", 'qn58');
    add(input, "책갈피 넣기…", 'qn59');
    add(input, "책갈피로 이동…", 'qn61');
    add(input, "책갈피 지우기…", 'qn60');
    add(input, "선택 글자에 하이퍼링크…", 'qn62', 'K');
    auto sheets = new BMenu("쪽");
    add(sheets, "쪽 찾아가기…", 'qn50', 'G');
    add(sheets, "쪽 나누기", 'qn51');
    add(sheets, "단 나누기", 'qn52');
    auto columns = new BMenu("다단");
    sheets->AddItem(columns);
    for (int i = 1; i <= 8; i++)
      add(columns, (std::to_string(i) + "단").c_str(), 'qco0' + i);
    bar->AddItem(sheets);
    add(sheets, "편집 용지…", 'pgdf');
    sheets->AddSeparatorItem();
    add(sheets, "머리말 편집", 'head', 'H', B_SHIFT_KEY);
    add(sheets, "꼬리말 편집", 'foot', 'F', B_SHIFT_KEY);
    add(sheets, "쪽 번호 매기기…", 'pnum', 'N', B_SHIFT_KEY);
    auto table = new BMenu("표");
    bar->AddItem(table);
    add(table, "현재 줄 선택", RowCells);
    add(table, "현재 칸 선택", ColCells);
    add(table, "표 전체 선택", AllCells);
    table->AddSeparatorItem();
    add(table, "셀 합치기", MergeCells);
    add(table, "병합 해제", UnmergeCells);
    add(table, "셀 나누기", SplitCells);
    add(table, "셀 너비를 같게", EqualW);
    add(table, "셀 높이를 같게", EqualH);
    add(table, "셀 내용 지우기", BlockClear);
    auto styleMenu = [&](const char *title) {
      auto menu = new BMenu(title);
      table->AddItem(menu);
      return menu;
    };
    auto property = [](BMenu *menu, const char *title, const string &json) {
      auto m = new BMessage('cprp');
      m->AddString("properties", json.c_str());
      menu->AddItem(new BMenuItem(title, m));
    };
    auto fill = styleMenu("셀 배경색");
    property(fill, "없음", R"({"fillType":"none"})");
    const char *shades[][2] = {{"하늘색", "#dcecff"}, {"연노랑", "#fff1ad"},
                               {"연두색", "#d9f3cf"}, {"분홍색", "#ffdee5"},
                               {"연보라", "#e9ddff"}, {"회색", "#e2e6eb"},
                               {"흰색", "#ffffff"}};
    for (auto &shade : shades)
      property(fill, shade[0],
               string(R"({"fillType":"solid","fillColor":")") + shade[1] +
                   R"("})");
    auto lines = styleMenu("각 셀 테두리");
    int n = 0;
    for (auto title : {"없음", "가는 실선", "굵은 실선", "점선"}) {
      string edge = string(R"({"type":)") +
                    std::to_string(n == 0   ? 0
                                   : n == 3 ? 3
                                            : 1) +
                    R"(,"width":)" + std::to_string(n == 2 ? 8 : 1) +
                    R"(,"color":"#202020"})";
      property(lines, title,
               "{\"borderLeft\":" + edge + ",\"borderRight\":" + edge +
                   ",\"borderTop\":" + edge + ",\"borderBottom\":" + edge +
                   "}");
      ++n;
    }
    auto align = styleMenu("셀 세로 정렬");
    property(align, "위", R"({"verticalAlign":0})");
    property(align, "가운데", R"({"verticalAlign":1})");
    property(align, "아래", R"({"verticalAlign":2})");
    auto padding = styleMenu("셀 안 여백");
    for (int mm : {0, 1, 2, 3, 5}) {
      string v = std::to_string(int(std::round(mm * 7200 / 25.4)));
      property(padding, (std::to_string(mm) + " mm").c_str(),
               "{\"applyInnerMargin\":true,\"paddingLeft\":" + v +
                   ",\"paddingRight\":" + v + ",\"paddingTop\":" + v +
                   ",\"paddingBottom\":" + v + "}");
    }
    auto calc = new BMenu("블록 계산");
    table->AddItem(calc);
    add(calc, "합계", BlockSum);
    add(calc, "평균", BlockMean);
    add(calc, "곱", BlockProduct);
    auto easy = new BMenu("가로·세로 계산");
    table->AddItem(easy);
    add(easy, "가로 합계", 'xsum');
    add(easy, "세로 합계", 'ysum');
    add(easy, "가로 평균", 'xavg');
    add(easy, "세로 평균", 'yavg');
    add(easy, "가로 곱", 'xprd');
    add(easy, "세로 곱", 'yprd');
    add(table, "자릿점 넣기", 'cmad');
    add(table, "자릿점 빼기", 'cmrm');
    table->AddSeparatorItem();
    add(table, "본문 폭에 맞추기", 'tfit');
    add(table, "현재 줄부터 표 나누기", 'tspl');
    add(table, "다음 표 붙이기", 'tjon');
    add(table, "행과 열 바꾸기", 'ttrn');
    auto breaks = new BMenu("쪽 경계에서");
    table->AddItem(breaks);
    add(breaks, "나누지 않음", 'tbr0');
    add(breaks, "셀 안에서도 나누기", 'tbr2');
    add(breaks, "셀 단위로 나누기", 'tbr1');
    add(table, "첫 줄을 제목으로 반복", 'trep');
    add(table, "제목 반복 해제", 'tnoR');
    auto obj = new BMenu("개체");
    bar->AddItem(obj);
    add(obj, "표 넣기", NewTable);
    add(obj, "그림 넣기…", NewPicture);
    add(obj, "수식 넣기", NewEquation);
    add(obj, "첫 개체 선택", EditObjects, 'E');
    add(obj, "마지막 변경 취소", UndoObject);
    file->AddSeparatorItem();
    add(file, "닫기", B_QUIT_REQUESTED, 'W');
    add(edit, "실행 취소", B_UNDO, 'Z');
    add(edit, "다시 실행", 'redo', 'Z', B_SHIFT_KEY);
    add(edit, "잘라내기", B_CUT, 'X');
    add(edit, "복사", B_COPY, 'C');
    add(edit, "붙여넣기", B_PASTE, 'V');
    add(edit, "전체 선택", B_SELECT_ALL, 'A');
    auto convert = new BMenu("글자 바꾸기");
    edit->AddItem(convert);
    add(convert, "영문 → 한글 (두벌식)", 'en2k');
    add(convert, "영문 자판 → 한글 (세벌식 최종·문자 키)", 'en3k');
    add(convert, "한글 → 영문 (두벌식)", 'k2en');
    add(convert, "한글 자모로 풀기", 'kspl');
    add(convert, "한글 자모 합치기", 'kjon');
    add(convert, "문장 첫 글자만 대문자로", 'xsen');
    add(convert, "단어 첫 글자만 대문자로", 'xwrd');
    add(convert, "영문 대소문자 서로 바꾸기", 'xinv');
    add(convert, "영문 대문자로", 'xupp');
    add(convert, "영문 소문자로", 'xlow');
    add(convert, "영문·숫자·기호 전각으로", 'xful');
    add(convert, "영문·숫자·기호 반각으로", 'xhlf');
    add(edit, "현재 구역 찾기…", 'qn54');
    add(edit, "찾기…", 'fs36', 'F');
    add(edit, "찾아 바꾸기…", 'fs36', 'H');
    add(format, "굵게", Bold, 'B');
    add(format, "기울임", Italic, 'I');
    add(format, "글자 크게", Bigger);
    add(format, "글자 작게", Smaller);
    auto effects = [&](const char *title, int op, std::initializer_list<const char*> options) {
      auto menu = new BMenu(title);
      format->AddItem(menu);
      int i = 0;
      for (auto label : options) {
        auto msg = new BMessage('ceff');
        msg->AddInt32("op", op);
        msg->AddInt32("value", op == 26 || op == 27 ? atoi(label) : i);
        menu->AddItem(new BMenuItem(label, msg));
        ++i;
      }
    };
    auto languages = new BMenu("글꼴·장평·자간 적용 언어");
    languages->SetRadioMode(true);
    int langIndex=0;
    for (auto name:{"전체","한글","영문","한자","일본어","기타","기호","사용자"}) {
      auto msg=new BMessage('lang');
      msg->AddInt32("slot",langIndex);
      auto choice=new BMenuItem(name,msg);
      languages->AddItem(choice);
      if(langIndex++==0) choice->SetMarked(true);
    }
    format->AddItem(languages);
    effects("첨자", 23, {"보통", "위 첨자", "아래 첨자"});
    effects("외곽선", 24, {"없음", "실선", "파선", "점선", "일점쇄선", "이점쇄선", "긴 파선", "원형"});
    effects("그림자", 25, {"없음", "비연속", "연속"});
    effects("장평", 26, {"50%", "75%", "80%", "85%", "90%", "95%", "100%", "105%", "110%", "120%", "125%", "150%", "200%"});
    effects("자간", 27, {"-50%", "-20%", "-10%", "-5%", "-3%", "-2%", "-1%", "0%", "1%", "2%", "3%", "5%", "10%", "20%", "50%"});
    effects("양각·음각", 28, {"없음", "양각", "음각"});
    effects("강조점", 31, {"없음", "위 검은 점", "위 고리", "물결", "역 곡절", "옆점", "쌍점"});
    effects("커닝", 32, {"끄기", "켜기"});
    const std::initializer_list<const char*> strokeOptions = {
        "실선", "긴 점선", "점선", "일점쇄선", "이점쇄선", "긴 대시", "원형 점선",
        "가는 이중선", "가늘고 굵은 이중선", "굵고 가는 이중선", "삼중선", "물결", "이중 물결"};
    effects("밑줄 모양", 33, strokeOptions);
    effects("취소선 모양", 34, strokeOptions);
    effects("밑줄 위치",35,{"없음","아래","위","가운데"});
    auto values = new BMenu("글자 모양 직접 입력");
    format->AddItem(values);
    add(values, "장평…", 'cw37');
    add(values, "자간…", 'cs37');
    add(values, "상대 크기…", 'cr37');
    add(values, "글자 위치…", 'co37');
    for (int i=0;i<3;++i) {
      auto msg=new BMessage('cclr');
      msg->AddInt32("which",i);
      values->AddItem(new BMenuItem(i==0?"밑줄 색…":i==1?"취소선 색…":"그림자 색…",msg));
    }
    auto paragraphs = new BMenu("문단 모양");
    format->AddItem(paragraphs);
    int32 prop = 40;
    for (const char *label : {"왼쪽 여백", "오른쪽 여백", "문단 위 간격", "문단 아래 간격",
        "들여쓰기·내어쓰기", "줄 간격 고정값", "줄 간격 최소값", "줄 간격 여백만"}) {
      auto message = new BMessage('pa37');
      message->AddInt32("op",prop++);
      message->AddString("label",label);
      paragraphs->AddItem(new BMenuItem((string(label) + "…").c_str(),message));
    }
    paragraphs->AddSeparatorItem();
    auto paraChoices = [&](const char *title, std::initializer_list<const char*> choices) {
      auto menu = new BMenu(title);
      paragraphs->AddItem(menu);
      int32 value = 0;
      for (auto name : choices) {
        auto msg = new BMessage('pa37');
        msg->AddInt32("op",prop);
        msg->AddInt32("value",value++);
        menu->AddItem(new BMenuItem(name,msg));
      }
      ++prop;
    };
    for (auto label : {"외톨이줄 보호", "다음 문단과 함께", "문단 보호", "문단 앞에서 항상 쪽 나눔",
                       "글꼴에 어울리는 줄 높이", "한 줄로 입력", "한글과 영문 간격 자동 조절",
                       "한글과 숫자 간격 자동 조절"})
      paraChoices(label, {"끄기", "켜기"});
    paraChoices("영어 줄 나눔", {"단어", "하이픈", "글자"});
    paraChoices("한글 줄 나눔", {"어절", "글자"});
    paraChoices("개요 수준", {"일반 문단","1수준","2수준","3수준","4수준","5수준","6수준","7수준"});
    auto listMenu=new BMenu("문단 번호·글머리표");
    format->AddItem(listMenu);
    auto listOption=[](BMenu *menu,const char *label,int op,int value) {
      auto msg=new BMessage('pa37');
      msg->AddInt32("op",op);msg->AddInt32("value",value);
      menu->AddItem(new BMenuItem(label,msg));
    };
    listOption(listMenu,"번호·글머리표 해제",58,0);
    auto numbers=new BMenu("문단 번호");
    listMenu->AddItem(numbers);
    int fmt=0;
    for(auto name:{"1. 2. 3.","① ② ③","I. II. III.","i. ii. iii.","A. B. C.","a. b. c.","Ⓐ Ⓑ Ⓒ","ⓐ ⓑ ⓒ","가. 나. 다.","㉮ ㉯ ㉰","ㄱ. ㄴ. ㄷ.","㉠ ㉡ ㉢","일. 이. 삼.","一. 二. 三.","㊀ ㊁ ㊂"})
      listOption(numbers,name,59,fmt++);
    auto bullets=new BMenu("글머리표");
    listMenu->AddItem(bullets);
    const char *marks[]={"•","○","●","□","■","◆","◇","▶","✓","★","※","–"};
    int nmark=0;
    for(auto ch:U"•○●□■◆◇▶✓★※–") if(ch) listOption(bullets,marks[nmark++],60,ch);
    auto levels=new BMenu("목록 수준");
    listMenu->AddItem(levels);
    int level=0;
    for(auto name:{"1수준","2수준","3수준","4수준","5수준","6수준","7수준"}) listOption(levels,name,61,level++);
    listOption(listMenu,"직전 번호에 이어서",62,0);
    listOption(listMenu,"이전 목록에 이어서",62,-1);
    add(listMenu,"새 번호로 시작…",'rst4');
    auto codes=new BMenu("조판 부호 확인·지우기");
    edit->AddItem(codes);
    for(auto kind:{"탭","강제 줄 나눔","강제 쪽 나눔","묶음 빈 칸","고정폭 빈 칸","문단 번호 모양","개요 문단","덧말","글자 겹치기","책갈피","하이퍼링크","상호 참조","누름틀","현재 날짜","파일 경로","각주","미주","메모","교정 부호","머리말","꼬리말","쪽 번호 위치","표","그림","수식","글상자","차트"}) {
      auto msg=new BMessage('cod4');
      msg->AddString("type",kind);
      codes->AddItem(new BMenuItem(kind,msg));
    }
    add(format, "문서 글꼴 정보…", 'flst');
    add(format, "글꼴 파일 추가…", OpenDoc);
    AdvancedMenus(bar, edit, input, sheets, table, obj, format);
    auto bg = new BView(
        BRect(0, bar->Bounds().bottom + 1, Bounds().right, Bounds().bottom),
        "surface", B_FOLLOW_ALL, B_WILL_DRAW);
    bg->SetViewColor(225, 231, 237);
    AddChild(bg);
    BRect r = bg->Bounds();
    toolbar = new Toolbar(r.right);
    bg->AddChild(toolbar);
    previous = toolbar->Find(Prev);
    next = toolbar->Find(Next);
    formatBar = new FormatBar(r.right);
    bg->AddChild(formatBar);
    page = new Page(
        BRect(0, Ui(81), r.right - B_V_SCROLL_BAR_WIDTH - 1, r.bottom - Ui(34)));
    bg->AddChild(page);
    page->InstallBars();
    const float infoWidth = std::min(Ui(505), 555.f);
    pageStatus = new BStringView(
        BRect(r.right - infoWidth, r.bottom - Ui(32), r.right - Ui(10), r.bottom - Ui(2)),
        "page label", "", B_FOLLOW_RIGHT | B_FOLLOW_BOTTOM);
    pageStatus->SetTruncation(B_TRUNCATE_END);
    pageStatus->SetFontSize(Ui(12));
    pageStatus->SetViewColor(bg->ViewColor());
    bg->AddChild(pageStatus);
    bg->AddChild(new Clock());
    SetPulseRate(24000);
    // Keep the native text input client attached for IME, clipboard and undo.
    // All visible text, selections and cursor geometry come from rHWP.
    paper = new Paper(BRect(-10000, 0, -9200, 640));
    bg->AddChild(paper);
    status =
        new BStringView(BRect(Ui(12), r.bottom - Ui(32), r.right - infoWidth - Ui(8), r.bottom - Ui(2)),
                        "status", "", B_FOLLOW_LEFT_RIGHT | B_FOLLOW_BOTTOM);
    status->SetTruncation(B_TRUNCATE_END);
    status->SetFontSize(Ui(12));
    status->SetViewColor(bg->ViewColor());
    bg->AddChild(status);
    BMessenger target(this);
    BMessage picked(Picked);
    picturePanel = new BFilePanel(B_OPEN_PANEL, &target, nullptr, B_FILE_NODE,
                                  false, &picked);
    BMessage pwDest('pwdt');
    passwordSave =
        new BFilePanel(B_SAVE_PANEL, &target, nullptr, 0, false, &pwDest);
    BMessage passwordRequest('pwrd');
    passwordPanel = new BFilePanel(B_OPEN_PANEL, &target, nullptr, B_FILE_NODE,
                                   false, &passwordRequest);
    BMessage compare('comp');
    comparePanel = new BFilePanel(B_OPEN_PANEL, &target, nullptr, B_FILE_NODE,
                                  false, &compare);
    openPanel =
        new BFilePanel(B_OPEN_PANEL, &target, nullptr, B_FILE_NODE, false);
    savePanel = new BFilePanel(B_SAVE_PANEL, &target);
    BMessage pdf(WritePDF);
    pdfPanel = new BFilePanel(B_SAVE_PANEL, &target, nullptr, 0, false, &pdf);
    Load("");
  }
  ~Editor() {
    delete picturePanel;
    delete passwordSave;
    delete passwordPanel;
    delete comparePanel;
    delete openPanel;
    delete savePanel;
    delete pdfPanel;
  }
  bool QuitRequested() override {
    return FinishInner() && FinishObject() && FinishBand() && Discard();
  }
  void MessageReceived(BMessage *m) override {
    entry_ref ref;
    const char *name;
    if (inner) {
      switch (m->what) {
      case 'inno':
        FinishInner(true);
        return;
      case 'inok':
        FinishInner();
        return;
      case B_UNDO:
      case B_CUT:
      case B_COPY:
      case B_PASTE:
      case B_SELECT_ALL:
        inner->MessageReceived(m);
        return;
      case SelectPoint:
      case 'scrp':
      case 'more':
      case 'redo':
      case 'head':
      case 'foot':
      case 'rvon':
      case 'rvan':
      case 'rval':
      case 'rvad':
      case 'rvls':
      case 'rvok':
      case 'rvno':
      case NewDoc:
      case OpenDoc:
      case SaveDoc:
      case SaveAs:
      case B_SAVE_REQUESTED:
      case B_REFS_RECEIVED:
      case Print:
      case Export:
      case NewTable:
      case NewPicture:
      case NewEquation:
      case EditObjects:
      case Prev:
      case Next:
      case PageNext:
      case PageBack:
      case PageZoom:
      case 'qn50':
      case 'fs36':
      case 'cw37': case 'cs37': case 'cr37': case 'co37':
      case 'pa37':
      case 'ceff':
      case 'flst':
      case 'qn54':
      case 'pgdf':
      case 'pnum':
      case 'diff':
      case 'qn51':
      case 'qn52':
      case 'qn57':
      case 'qn58':
      case 'qn59':
      case 'qn60':
      case 'qn61':
      case 'qn62':
        if (!FinishInner())
          return;
        break;
      }
    }
    if (m->what == 'inni') {
      EditInner(m);
      return;
    }
    if (m->what == 'skch') {
      Sketch(m);
      return;
    }
    if (m->what >= 'qco1' && m->what <= 'qco8') {
      LayoutCommand(53, m->what - 'qco0');
      return;
    }
    switch (m->what) {
    case 'redo':
      History(true);
      return;
    case 'pwop':
      if (FinishInner() && FinishBand() && FinishObject()) {
        CloseQuick();
        passwordPanel->Show();
      }
      return;
    case 'pwrd':
      if (m->FindRef("refs", &ref) == B_OK && FinishInner() && FinishBand() &&
          FinishObject()) {
        protectedPath = BPath(&ref).Path();
        OpenQuick(120, "문서 암호");
      }
      return;
    case 'pwsw':
      if (FinishInner() && FinishBand() && FinishObject()) {
        CloseQuick();
        passwordSave->SetSaveText(Ends(path, ".hwpx") ? "보호 문서.hwpx"
                                                      : "보호 문서.hwp");
        passwordSave->Show();
      }
      return;
    case 'pwdt':
      if (m->FindRef("directory", &ref) == B_OK &&
          m->FindString("name", &name) == B_OK && FinishInner() &&
          FinishBand() && FinishObject()) {
        protectedPath = string(BPath(&ref).Path()) + "/" + name;
        OpenQuick(121, "새 암호");
      }
      return;
    case 'more':
      AdvancedMessage(m);
      return;
    case 'rvon':
    case 'rvok':
    case 'rvbk':
    case 'rvno':
    case 'rvan':
    case 'rval':
    case 'rvad':
    case 'rvls':
      Review(m->what);
      return;
    case 'diff':
      if (FinishBand() && FinishObject())
        comparePanel->Show();
      return;
    case 'comp': {
      string data;
      if (m->FindRef("refs", &ref) == B_OK && Read(BPath(&ref).Path(), data))
        Report(105, data);
      else
        Alert("비교할 문서를 읽지 못했습니다.");
      return;
    }
    case 'line': {
      int32 first, last, mode;
      bool along;
      if (m->FindInt32("first", &first) != B_OK ||
          m->FindInt32("last", &last) != B_OK ||
          m->FindInt32("mode", &mode) != B_OK ||
          m->FindBool("along", &along) != B_OK ||
          !page->SelectBlock(first, last))
        return;
      if (mode == 112 && first == last) {
        ClearBlock();
        pageStatus->SetText("셀 사이의 경계를 가로질러 끌어 주세요.");
        return;
      }
      int32 ratio;
      string dimensions = along ? "2 1" : "1 2";
      if (mode == 111 && m->FindInt32("ratio", &ratio) == B_OK)
        dimensions += "@" + std::to_string(ratio);
      ChangeObject(RangeCommand(mode == 112 ? 37 : 39), dimensions);
      return;
    }
    case 'cmad':
    case 'cmrm':
    case 'en2k': case 'en3k': case 'k2en': case 'kspl': case 'kjon':
    case 'xsen': case 'xwrd': case 'xinv':
    case 'xupp':
    case 'xlow':
    case 'xful':
    case 'xhlf':
    case 'xday':
    case 'xtim':
      TextCommand(m->what);
      return;
    case 'char':Characters();return;
    case 'chrs':{
      int32 dest=0;
      if(m->FindString("symbol",&name)!=B_OK)return;
      m->FindInt32("destination",&dest);
      BTextView *target=nullptr;
      if(dest==1 && quick)target=quick->query->TextView();
      if(dest==2 && quick && quick->replacement)target=quick->replacement->TextView();
      if(dest==3 && inner)target=inner;
      if(dest==4 && activeBand){activeBand->InsertSymbols(name);return;}
      if(target){
        int32 a,b;target->GetSelection(&a,&b);
        if(b>a)target->Delete(a,b);
        target->Insert(a,name,strlen(name));
        target->Select(a+strlen(name),a+strlen(name));target->MakeFocus();
      } else if (!dest) {
        int32 face = -1;
        m->FindInt32("fontIndex", &face);
        TextCommand('xsym',name,face);
      }
      return;
    }
    case 'xsym':
      if (m->FindString("symbol", &name) == B_OK)
        TextCommand(m->what, name);
      return;
    case 'qn50':
      OpenQuick(50, "이동할 쪽");
      return;
    case 'qn51':
      LayoutCommand(51);
      return;
    case 'qn52':
      LayoutCommand(52);
      return;
    case 'fs36':
      OpenQuick(103, "찾을 내용");
      if (quick && quick->kind == 103) quick->SetOptions(quick->mode);
      return;
    case 'qn54': 
      OpenQuick(54, "찾을 내용");
      return;
    case 'qn57':
      OpenQuick(57, "각주 내용");
      return;
    case 'qn58':
      OpenQuick(58, "미주 내용");
      return;
    case 'qn59':
      OpenQuick(59, "새 책갈피 이름");
      return;
    case 'qn60':
      OpenQuick(60, "지울 책갈피 이름");
      return;
    case 'qn61':
      OpenQuick(61, "이동할 책갈피 이름");
      return;
    case 'qn62':
      OpenQuick(62, "하이퍼링크 주소");
      return;
    case 'cw37': case 'cs37': case 'cr37': case 'co37':
      if (activeBand || paper->cellBlock || (objectTools && !cell)) {
        Alert("본문이나 셀 안에서 지정하세요.");
        return;
      }
      if (m->what == 'cw37') OpenQuick(162, "장평 (50~200%)");
      if (m->what == 'cs37') OpenQuick(163, "자간 (-50~50%)");
      if (m->what == 'cr37') OpenQuick(164, "상대 크기 (10~250%)");
      if (m->what == 'co37') OpenQuick(165, "글자 위치 (-100~100%)");
      return;
    case 'rst4':
      if(cell || activeBand || objectTools){Alert("본문 번호 문단을 선택하세요.");return;}
      OpenQuick(192,"시작 번호");return;
    case 'cod4': {
      const char *type;
      if(m->FindString("type",&type)!=B_OK) return;
      CloseQuick();
      if(!FinishBand()||!FinishObject()||!CommitText())return;
      Action op;op.kind=190;
      vector<Entry> hits;
      if(!Inspect(op,type,hits))return;
      if(hits.empty()){Alert("해당 조판 부호가 없습니다.");return;}
      size_t i=0;
      while(i<hits.size()){
        string message=string(type)+"  "+std::to_string(i+1)+" / "+std::to_string(hits.size())+"\n"+hits[i].label+
          "\n개체를 지우면 그 안의 내용도 사라집니다.";
        int choice=(new BAlert("조판 부호",message.c_str(),"닫기","지우기…",i+1<hits.size()?"다음":nullptr))->Go();
        if(choice==2){++i;continue;}
        if(choice!=1)return;
        string warning=string(type)+" 부호를 지웁니다. 전체를 선택하면 모든 구역이 대상입니다.";
        int confirm=(new BAlert("조판 부호 삭제",warning.c_str(),"취소","이 항목",hits.size()>1?"문서 전체":nullptr,B_WIDTH_AS_USUAL,B_WARNING_ALERT))->Go();
        if(confirm!=1&&confirm!=2)return;
        op.kind=191;op.a=confirm==2?uint32(-1):uint32(i);op.b=hits.size();
        ChangeObject(op,type);
        return;
      }
      return;
    }
    case 'pa37': {
      if (activeBand || paper->cellBlock || (objectTools && !cell)) {
        Alert("본문 또는 셀 안에서 문단을 선택하세요.");
        return;
      }
      int32 op, value;
      if (m->FindInt32("op",&op) != B_OK || op < 40 || op > 62) return;
      if (op < 48 && m->FindString("label",&name) == B_OK) {
        OpenQuick(130 + op,(string(name) + " (pt)").c_str());
        if (quick) quick->status->SetText(op == 44 ? "내어쓰기는 음수로 입력" : "포인트 단위로 입력");
      } else if (op >= 48 && m->FindInt32("value",&value) == B_OK) {
        CloseQuick();
        ApplyFormat(op,value);
      }
      return;
    }
    case 'cp39': {
      int32 kind;
      if(m->FindInt32("kind",&kind)!=B_OK||kind<185||kind>189) return;
      if(activeBand||paper->cellBlock||(objectTools&&!cell)){Alert("본문 또는 셀에서 글자를 선택하세요.");return;}
      CloseQuick();
      m->FindInt32("shape",&composeShape);
      m->FindInt32("stack",&composeStack);
      if(kind>=188) InlineControl(kind,"");
      else {
        OpenQuick(kind,kind==187?"안쪽 크기":kind==185?"위 덧말":"아래 덧말");
        if(!quick) return;
        if(kind==187){
          quick->query->SetText("100");
          quick->query->TextView()->SelectAll();
          quick->status->SetText("50~150% · 10% 단위 · 공백 없이 최대 9자");
        } else quick->status->SetText("선택한 본말에 추가 · 개체 위치에서 고치기");
      }
      return;
    }
    case 'atrg': case 'atex': case 'atin': case 'atdl': {
      const char *abbr="";
      if(m->what=='atin'||m->what=='atdl') {
        if(m->FindString("abbr",&abbr)!=B_OK) return;
      }
      CloseQuick();
      Phrase(m->what,abbr);
      return;
    }
    case 'lang': {
      int32 slot;
      if(m->FindInt32("slot",&slot)==B_OK && slot>=0 && slot<=7) {
        paper->language=slot;
        pageStatus->SetText(slot?"지정 언어의 글꼴·장평·자간·상대 크기·위치를 바꿉니다.":"전체 언어에 적용합니다.");
      }
      return;
    }
    case 'cclr': {
      int32 which;
      if(m->FindInt32("which",&which)==B_OK && which>=0 && which<3) {
        OpenQuick(181+which,which==0?"밑줄 색":which==1?"취소선 색":"그림자 색");
        if(quick) quick->status->SetText("예) #2080FF");
      }
      return;
    }
    case 'ceff': {
      int32 op, value;
      if (activeBand || paper->cellBlock || (objectTools && !cell)) {
        Alert("본문 또는 표 셀 안에서 글자 모양을 지정하세요.");
        return;
      }
      if (m->FindInt32("op", &op) == B_OK && op >= 23 && op <= 38 &&
          m->FindInt32("value", &value) == B_OK)
        ApplyFormat(op, value);
      return;
    }
    case 'flst': {
      string data;
      if (!Snapshot(data, true)) return;
      Job report(data, section);
      report.op.kind = 160;
      if (!report.Execute()) { Alert(report.output); return; }
      auto win = new BWindow(BRect(0,0,520,360), "문서 글꼴 정보",
                             B_TITLED_WINDOW, B_NOT_RESIZABLE | B_NOT_ZOOMABLE);
      auto view = new BTextView(BRect(0,0,500,359), "faces", BRect(14,12,482,345),
                                B_FOLLOW_ALL, B_WILL_DRAW | B_NAVIGABLE);
      view->MakeEditable(false);
      view->SetText(report.output.c_str());
      win->AddChild(new BScrollView("fonts", view, B_FOLLOW_ALL, 0, false, true));
      win->CenterOnScreen();
      win->Show();
      return;
    }
    case 'fopt': {
      int32 option;
      if (quick && quick->kind == 103 && m->FindInt32("condition",&option)==B_OK)
        quick->SetOptions(option);
      return;
    }
    case 'qnxt':
    case 'qrun':
    case 'qone':
    case 'qall':
    case 'qprv':
      Query(m->what);
      return;
    case 'qend':
      CloseQuick();
      return;
    case SelectPoint:
    case NewDoc:
    case OpenDoc:
    case SaveDoc:
    case SaveAs:
    case Print:
    case Export:
    case B_REFS_RECEIVED:
    case B_SAVE_REQUESTED:
    case Prev:
    case Next:
    case NewTable:
    case NewPicture:
    case NewEquation:
    case EditObjects:
    case UndoObject:
    case 'pnum':
    case 'pgdf':
    case 'head':
    case 'foot':
      CloseQuick();
      break;
    }
    switch (m->what) {
    case PageNext:
    case PageBack:
      if (!cell && !FinishObject())
        return;
      break;
    case 'cprp': {
      if (m->FindString("properties", &name) == B_OK && ApplySpots(name))
        return;
      if (!cell || m->FindString("properties", &name) != B_OK) {
        pageStatus->SetText("표 안에서 셀이나 블록을 선택하세요.");
        return;
      }
      auto b = page->block.para >= 0 ? page->block : page->CellRange(cell);
      auto op = selectedObject.op;
      op.kind = 65;
      op.a = b.top;
      op.b = b.left;
      op.cell = (uint32(b.bottom) << 16) | uint32(b.right);
      ChangeObject(op, name);
      return;
    }
    case 'tfit':
      TableCommand(43);
      return;
    case 'tspl':
      TableCommand(44);
      return;
    case 'tjon':
      TableCommand(45);
      return;
    case 'ttrn':
      TableCommand(46);
      return;
    case 'tbr0':
    case 'tbr1':
    case 'tbr2':
      TableCommand(47, m->what - 'tbr0');
      return;
    case 'trep':
      TableCommand(63);
      return;
    case 'tnoR':
      TableCommand(64);
      return;
    case RowCells:
    case ColCells:
    case AllCells:
      SelectExtent(m->what);
      return;
    case BlockClear:
    case BlockSum:
    case BlockMean:
    case 'xsum':
    case 'ysum':
    case 'xavg':
    case 'yavg':
    case 'xprd':
    case 'yprd':
    case BlockProduct:
      UseBlock(m->what);
      return;
    case B_COPY:
    case B_PASTE:
    case B_CUT:
    case B_SELECT_ALL:
      if (paper->cellBlock && CurrentFocus() == paper) {
        if (m->what == B_SELECT_ALL)
          SelectExtent(AllCells);
        else
          UseBlock(m->what);
        return;
      }
      break;
    case EqualW:
    case EqualH:
      ChangeCells(m->what);
      return;
    case 'scrp': {
      int target = page->RequestedPage();
      if (target >= 0 && !activeBand && target != page->index &&
          (cell || FinishObject()))
        DisplayPage(target);
      page->EndScroll();
      return;
    }
    case 'opab':
      NextOperand();
      return;
    case 'oful':
      if (page->formula) {
        auto script = FormulaScript();
        SelectOperand(script, {});
        PreviewFormula();
      }
      return;
    case 'oesc':
    case 'oend':
      FinishObject(m->what == 'oesc');
      return;
    case 'mult': {
      int32 id;
      if (m->FindInt32("id", &id) == B_OK) ToggleObject(id);
      return;
    }
    case SetObject:
      ResizeObject(m);
      return;
    case Choose:
      if (selectedObject.op.kind == 6)
        PickImage(true);
      return;
    case Picked:
      if (m->FindRef("refs", &ref) == B_OK)
        InsertPicture(ref);
      return;
    case Apply:
      if (page->formula) {
        page->formula->MakeFocus();
        return;
      }
      if (selectedObject.op.kind == 6) {
        auto a = selectedObject.op;
        a.kind = 17;
        auto hu = [](const char *s) {
          double mm = atof(s);
          return mm > 0 && mm <= 1058 ? lround(mm * 7200 / 25.4) : 0L;
        };
        a.a = hu(objectTools->width->Text());
        a.b = hu(objectTools->height->Text());
        ChangeObject(a);
      }
      return;
    case 'begb':
      if (cell)
        MarkBlock(cell);
      return;
    case 'arrb': {
      int32 key;
      if (paper->cellBlock && m->FindInt32("key", &key) == B_OK) {
        auto target = page->Neighbor(blockEnd, key);
        if (target && MarkBlock(target))
          DisplayPage(page->index, true, true, target);
      }
      return;
    }
    case MergeCells:
    case UnmergeCells:
    case SplitCells:
      ChangeCells(m->what);
      return;
    case Remove:
    case AddRow:
    case AddCol:
    case DropRow:
    case DropCol: {
      if (!objectTools)
        return;
      auto a = selectedObject.op;
      if (m->what == Remove && (a.kind == 66 || page->selection.size() > 1)) {
        ChangeGroup(a, 67);
        return;
      }
      if (m->what != Remove && a.kind != 4)
        return;
      a.kind = m->what == Remove    ? 11
               : m->what == AddRow  ? 7
               : m->what == AddCol  ? 8
               : m->what == DropRow ? 9
                                    : 10;
      ChangeObject(a);
      return;
    }
    case Bigger:
    case Smaller:
      if (page->formula) {
        char s[24];
        snprintf(
            s, sizeof s, "%g",
            std::clamp(int(FormulaSize()) + (m->what == Bigger ? 100 : -100),
                       100, 20000) /
                100.);
        objectTools->width->SetText(s);
        page->formula->MakeFocus();
        return;
      }
      if (page->objectId)
        return;
      break;
    case 'cvis':
    case 'pvis':
      if (!cell && !FinishObject())
        return;
      break;
    case Bold:
    case Italic:
      if (page->formula || page->objectId)
        return;
      break;
    case SelectPoint: {
      int32 phase = 0;
      m->FindInt32("phase", &phase);
      int32 x, y;
      if (phase != 3 && page->formula && m->FindInt32("x", &x) == B_OK &&
          m->FindInt32("y", &y) == B_OK && ChooseOperand(x, y))
        return;
      if ((page->formula || page->objectId) && phase == 3)
        return;
      if (!cell && !FinishObject())
        return;
      break;
    }
    case NewDoc:
    case OpenDoc:
    case SaveDoc:
    case SaveAs:
    case Print:
    case Export:
    case B_REFS_RECEIVED:
    case B_SAVE_REQUESTED:
    case Prev:
    case Next:
    case NewTable:
    case NewPicture:
    case NewEquation:
    case EditObjects:
    case UndoObject:
    case 'pnum':
    case 'pgdf':
    case 'head':
    case 'foot':
      if (!FinishObject())
        return;
      break;
    }
    switch (m->what) {
    case NewPicture:
      if (activeBand) {
        BMessage pic('bpic');
        activeBand->MessageReceived(&pic);
        return;
      }
      break;
    case 'head':
    case 'foot':
      EditBand(m->what == 'head', m);
      return;
    case 'live':
    case 'sync':
    case 'bsdr':
    case 'bsiz':
    case 'bpic':
    case 'bimg':
    case 'bfld':
    case 'bdel':
    case 'pick':
      if (activeBand)
        activeBand->MessageReceived(m);
      return;
    case 'drop':
      if (activeBand &&
          (new BAlert("삭제", "선택한 범위의 내용을 지우시겠습니까?", "취소",
                      "지우기"))
                  ->Go() == 1)
        FinishBand(false, true);
      return;
    case 'bcxl':
      FinishBand(true);
      return;
    case 'band':
      FinishBand();
      return;
    case B_COPY:
    case B_CUT:
    case B_PASTE:
    case B_SELECT_ALL:
    case B_UNDO:
      if (activeBand) {
        if (auto t = dynamic_cast<BTextView *>(CurrentFocus()))
          t->MessageReceived(m);
        return;
      }
      break;
    case PageZoom:
    case 'rvis':
      break;
    case Bold:
    case Italic:
    case Bigger:
    case Smaller:
      if (activeBand) {
        pageStatus->SetText(
            "본문으로 돌아가면 글자 서식을 변경할 수 있습니다.");
        return;
      }
      break;
    case NewDoc:
    case OpenDoc:
    case SaveDoc:
    case SaveAs:
    case Print:
    case Export:
    case B_REFS_RECEIVED:
    case B_SAVE_REQUESTED:
    case Prev:
    case Next:
    case NewTable:
    case NewEquation:
    case EditObjects:
    case UndoObject:
    case PageBack:
    case PageNext:
    case 'pnum':
    case 'pgdf':
    case 'cvis':
    case 'pvis':
    case SelectPoint:
      if (!FinishBand())
        return;
      break;
    }
    switch (m->what) {
    case 'pnum':
      Numbering();
      break;
    case 'nset':
      ChangeFolio(m);
      break;
    case 'pgdf':
      SetupPage();
      break;
    case 'papp':
      ChangePage(m);
      break;
    case NewDoc:
      Load("");
      break;
    case OpenDoc:
      openPanel->Show();
      break;
    case B_REFS_RECEIVED:
      if (m->FindRef("refs", &ref) == B_OK)
        Load(BPath(&ref).Path());
      break;
    case SaveDoc:
      if (!path.empty()) {
        Save(path);
        break;
      }
      [[fallthrough]];
    case SaveAs:
      savePanel->SetSaveText(path.empty() ? "새 문서.hwp"
                                          : BPath(path.c_str()).Leaf());
      savePanel->Show();
      break;
    case B_SAVE_REQUESTED:
      if (m->FindRef("directory", &ref) == B_OK &&
          m->FindString("name", &name) == B_OK)
        Save(string(BPath(&ref).Path()) + "/" + name);
      break;
    case Prev:
    case Next: {
      int to = section + (m->what == Next ? 1 : -1);
      if (to >= 0 && to < total)
        Jump(to);
      break;
    }
    case 'pOff':
      SetPen(-1);
      break;
    case 'drag': {
      if (page->block.para >= 0)
        return;
      int32 a, b;
      paper->GetSelection(&a, &b);
      if (paper->pen >= 0 && a < b)
        ApplyFormat(19, paper->pen);
      break;
    }
    case 'inks':
    case 'deco': {
      int32 op, v = -1;
      if (m->FindInt32("op", &op) != B_OK || op < 18 || op > 21)
        break;
      if (m->what == 'inks' && m->FindInt32("value", &v) != B_OK)
        break;
      if (op == 19)
        Highlight(v);
      else if (op == 18 && v >= 0)
        ApplyFormat(op, v);
      else if (op >= 20)
        ApplyFormat(op, formatBar->ToggleValue(op));
      break;
    }
    case 'lsin':
    case 'lset':
    case 'lsup':
    case 'lsdn': {
      int32 v = 0;
      if (m->what == 'lsin')
        v = formatBar->ReadSpacing();
      else if (m->what == 'lset')
        m->FindInt32("value", &v);
      else
        v = formatBar->SpacingStep(m->what == 'lsup' ? 5 : -5);
      if (v)
        ApplyFormat(22, v);
      else {
        Alert("줄간격은 1~500% 사이의 정수로 입력하세요.");
        paper->MakeFocus();
      }
      break;
    }
    case 'font':
    case 'pset':
    case 'ptin':
    case 'algn': {
      int32 v;
      if (m->what == 'algn') {
        if (m->FindInt32("align", &v) == B_OK)
          ApplyFormat(10 + v, 0);
      } else if (m->what == 'ptin') {
        v = formatBar->ReadSize();
        if (v)
          ApplyFormat(17, v);
        else {
          Alert("글자 크기는 1~4096 pt 사이의 숫자를 입력하세요.");
          paper->MakeFocus();
        }
      } else if (m->FindInt32("value", &v) == B_OK)
        ApplyFormat(m->what == 'font' ? 16 : 17, v);
      break;
    }
    case Bold:
    case Italic:
      paper->Format(m->what);
      break;
    case Bigger:
    case Smaller:
      ApplyFormat(17, formatBar->StepSize(m->what == Bigger ? 100 : -100));
      break;
    case SelectPoint:
      Hit(m);
      break;
    case EditObjects:
      Manage(page->FirstObject());
      break;
    case NewTable: {
      auto a = Insertion(3);
      a.a = a.b = 2;
      ChangeObject(a);
    } break;
    case NewPicture:
      PickImage(false);
      break;
    case NewEquation: {
      auto a = Insertion(5);
      a.a = 1400;
      BeginFormula({a, "{a} over {b}"}, 0);
    } break;

    case UndoObject:
      History(false);
      break;
    case PageBack:
      DisplayPage(page->index - 1);
      break;
    case PageNext:
      DisplayPage(page->index + 1);
      break;
    case 'rset':
      ApplyDocumentFormat(m);
      break;
    case 'rvis':
      page->showRuler = !page->showRuler;
      rulerMenu->SetMarked(page->showRuler);
      page->Invalidate();
      break;
    case 'cvis':
    case 'pvis': {
      auto item = m->what == 'cvis' ? codeMenu : paragraphMenu;
      item->SetMarked(!item->IsMarked());
      DisplayPage(page->index, false, due != 0);
      break;
    }
    case PageZoom:
      page->Toggle();
      toolbar->Find(PageZoom)->SetLabel(page->IsFit() ? "150%" : "쪽 맞춤");
      break;
    case Export: {
      string filename = path.empty() ? "새 문서" : BPath(path.c_str()).Leaf();
      if (Ends(filename, ".hwp") || Ends(filename, ".hwpx"))
        filename.resize(filename.rfind('.'));
      pdfPanel->SetSaveText((filename + ".pdf").c_str());
      pdfPanel->Show();
      break;
    }
    case WritePDF:
      if (m->FindRef("directory", &ref) == B_OK &&
          m->FindString("name", &name) == B_OK)
        ExportPDF(string(BPath(&ref).Path()) + "/" + name);
      break;
    case Print: {
      string bytes;
      if (Snapshot(bytes, true))
        page->PrintPages(bytes);
      break;
    }
    case 'cell': {
      int32 step;
      if (m->FindInt32("step", &step) == B_OK)
        MoveCell(step);
      break;
    }
    case 'vert': {
      bool down = false;
      m->FindBool("down", &down);
      Vertical(down);
      break;
    }
    case Changed:
      if (paper->dirty)
        checkpointDue = system_time() + 900000;
      due = system_time() + 22000;
      Refresh();
      break;
    case B_COPY:
    case B_CUT:
    case B_PASTE:
    case B_SELECT_ALL:
    case B_UNDO:
      if (CurrentFocus() && CurrentFocus() != paper &&
          dynamic_cast<BTextView *>(CurrentFocus())) {
        CurrentFocus()->MessageReceived(m);
        break;
      }
      if (m->what == B_UNDO)
        History(false);
      else
        paper->MessageReceived(m);
      break;
    default:
      BWindow::MessageReceived(m);
    }
  }
};
class App : public BApplication {
  Editor *editor;

public:
  App() : BApplication("application/x-vnd.RenkuHWP") { editor = new Editor(); }
  void ReadyToRun() override { editor->Show(); }
  void RefsReceived(BMessage *m) override { editor->PostMessage(m); }
  void ArgvReceived(int32 argc, char **argv) override {
    entry_ref ref;
    if (argc > 1 && get_ref_for_path(argv[1], &ref) == B_OK) {
      BMessage msg(B_REFS_RECEIVED);
      msg.AddRef("refs", &ref);
      RefsReceived(&msg);
    }
  }
};
int main() {
  App app;
  app.Run();
  return 0;
}
