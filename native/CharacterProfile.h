#pragma once
#include <map>
#include <set>
#include <sstream>

extern "C" const char *renku_catalog_2022();

// A local profile can describe a specific desktop release. Labels are
// independent from the internal category name; preserve list order verbatim.
struct CharacterProfile {
  struct Area {
    string label, category;
  };
  vector<Area> order[4];
  std::map<uint32, string> codes;
  static string Path() {
    auto home = getenv("HOME");
    return home ? string(home) + "/config/settings/RenkuHWP-Hanword2024.rhc" : "";
  }
  static bool Valid(const string &s, size_t limit) {
    if (s.empty() || s.size() > 4 * limit)
      return false;
    size_t i = 0;
    while (i < s.size()) {
      if (!limit--)
        return false;
      unsigned char b = s[i++];
      if (b >= 0xf5 || (b >= 128 && b < 194))
        return false;
      int count = b < 128 ? 0 : b < 224 ? 1 : b < 240 ? 2 : 3;
      uint32 n = count ? b & (127 >> (count + 1)) : b;
      if (i + count > s.size())
        return false;
      for (int j = 0; j < count; j++) {
        unsigned char c = s[i++];
        if ((c & 192) != 128)
          return false;
        n = (n << 6) | (c & 63);
      }
      if ((count == 2 && n < 2048) || (count == 3 && n < 65536) || n < 32 ||
          (n >= 127 && n < 160) || (n >= 0xd800 && n <= 0xdfff) ||
          n > 0x10ffff || (n & 65535) >= 65534 || n == 0xfffd)
        return false;
    }
    return true;
  }
  bool Parse(const string &bytes, const char *format = "Hanword2024/1") {
    if (bytes.size() > 4 * 1024 * 1024)
      return false;
    std::istringstream stream(bytes);
    string line;
    std::set<string> categories[4];
    bool header = false;
    while (std::getline(stream, line)) {
      if (!line.empty() && line.back() == '\r')
        line.pop_back();
      if (!header) {
        if (line != format)
          return false;
        header = true;
        continue;
      }
      if (line.empty())
        continue;
      auto split = line.find('\t');
      if (split == string::npos)
        return false;
      auto key = line.substr(0, split), value = line.substr(split + 1);
      if (key.size() == 2 && key[0] == '@' && key[1] >= '0' && key[1] <= '3') {
        int t = key[1] - '0';
        auto pos = value.find('\t');
        auto label = value.substr(0, pos);
        auto category = pos == string::npos ? label : value.substr(pos + 1);
        if (!Valid(label, 96) || !Valid(category, 96) ||
            order[t].size() >= 1024 || !categories[t].insert(category).second)
          return false;
        order[t].push_back({label, category});
      } else {
        if (key.size() != 4 ||
            key.find_first_not_of("0123456789abcdefABCDEF") != string::npos ||
            !Valid(value, 8))
          return false;
        uint32 code = strtoul(key.c_str(), nullptr, 16);
        if (code < 0x80 || !codes.emplace(code, value).second)
          return false;
      }
    }
    return header &&
           (!codes.empty() || !order[0].empty() || !order[1].empty() ||
            !order[2].empty() || !order[3].empty());
  }
  void Load() {
    string bytes;
    CharacterProfile p;
    if (!Parse(renku_catalog_2022(), "Hanword2022/1"))
      Alert("내장 HNC 문자표를 읽을 수 없습니다.");
    if (Read(Path(), bytes) && p.Parse(bytes)) {
      for (int i = 0; i < 4; ++i)
        order[i] = std::move(p.order[i]);
      for (auto &entry : p.codes)
        codes[entry.first] = std::move(entry.second);
    }
  }
  static void Install(const string &file) {
    CharacterProfile p;
    string bytes;
    if (!Read(file, bytes) || !p.Parse(bytes)) {
      Alert("문자표 파일을 확인하세요. 기존 설정을 유지합니다.");
      return;
    }
    int count = 0;
    for (auto &v : p.order)
      count += v.size();
    auto msg =
        string("한글 2024용 HNC 코드 ") + std::to_string(p.codes.size()) +
        "개와 영역 순서 " + std::to_string(count) +
        "개로 문자표 설정을 교체할까요?\n다음에 문자표를 열 때부터 적용됩니다.";
    if ((new BAlert("문자표", msg.c_str(), "취소", "적용"))->Go() == 1 &&
        !Write(Path(), bytes))
      Alert("문자표 설정을 저장할 수 없습니다.");
  }
};
