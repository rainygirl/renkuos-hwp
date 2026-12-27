#pragma once
#include <string>
namespace EnglishCase {
enum Mode { Sentence, Word, Invert };
inline std::string convert(std::string text, Mode mode) {
  bool start = true;
  for (size_t i = 0; i < text.size(); ++i) {
    char c = text[i];
    bool lower = c >= 'a' && c <= 'z';
    if (lower || (c >= 'A' && c <= 'Z')) {
      bool upper = mode == Invert ? lower : start;
      if (upper == lower) text[i] += lower ? -32 : 32;
      start = false;
    } else if (mode == Word) {
      if (c != '\'' && !(c >= '0' && c <= '9')) start = true;
    } else if (c == '.' || c == '?' || c == '!' || c == '\n' || c == '\r') {
      start = true;
    }
  }
  return text;
}
}
