#include "../native/EnglishCase.h"
#include <cassert>
int main() {
  using namespace EnglishCase;
  assert(convert("HELLO! 'it's ME'.\n테스트 aBC",Sentence)=="Hello! 'It's me'.\n테스트 Abc");
  assert(convert("HELLO, it'S ME", Word)=="Hello, It's Me");
  assert(convert("한글 Cat 12",Invert)=="한글 cAT 12");
}
