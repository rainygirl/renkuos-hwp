#include "../native/KeyConvert.h"
#include <cassert>
using namespace keyconvert;
int main(){
  assert(convert("gksrmf! 123😀",Two)=="한글! 123😀");
  assert(convert("한글! 123😀",English)=="gksrmf! 123😀");
  assert(convert("ㅎㅏㄴㄱㅡㄹ",Join)=="한글");
  for(unsigned c=0xac00;c<=0xd7a3;++c){
    std::string s;push(s,c);
    assert(convert(convert(s,Split),Join)==s);
    assert(convert(convert(s,English),Two)==s);
  }
}
