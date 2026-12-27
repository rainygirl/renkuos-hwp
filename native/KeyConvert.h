#pragma once
#include "koreanime/Hangul.h"
#include <string>
#include <cstring>

namespace keyconvert {
enum Mode {Two, Three, English, Split, Join};
inline void push(std::string &out,unsigned c) {
  if(!c) return;
  char buf[5];
  int n=koreanime::EncodeUTF8(c,buf);
  out.append(buf,n);
}
inline unsigned key(unsigned char c) {
  if(c>='A' && c<='Z') c+='a'-'A';
  const char *rows[]={"qwertyuiop","asdfghjkl","zxcvbnm"};
  const int starts[]={0x27,0x3c,0x4c};
  if(c) for(int i=0;i<3;i++)
    if(auto p=std::strchr(rows[i],c)) return starts[i]+unsigned(p-rows[i]);
  return 0;
}
inline std::string convert(const std::string &text,Mode mode) {
  static const char *initial[]={"r","R","s","e","E","f","a","q","Q","t","T","d","w","W","c","z","x","v","g"};
  static const char *medial[]={"k","o","i","O","j","p","u","P","h","hk","ho","hl","y","n","nj","np","nl","b","m","ml","l"};
  static const char *final[]={"","r","R","rt","s","sw","sg","e","f","fr","fa","fq","ft","fx","fv","fg","a","q","qt","t","T","d","w","c","z","x","v","g"};
  static const char *single[]={"r","R","rt","s","sw","sg","e","E","f","fr","fa","fq","ft","fx","fv","fg","a","q","Q","qt","t","T","d","w","W","c","z","x","v","g"};
  koreanime::Composer composer;
  std::string out;
  for(size_t i=0;i<text.size();) {
    size_t from=i;
    unsigned c=(unsigned char)text[i++];
    if((c&0xf0)==0xe0 && i+1<text.size() && (text[i]&0xc0)==0x80 && (text[i+1]&0xc0)==0x80) {
      c=((c&15)<<12)|((text[i]&63)<<6)|(text[i+1]&63);
      i+=2;
    }
    if(mode==English || mode==Split) {
      if(c>=0xac00 && c<=0xd7a3) {
        unsigned n=c-0xac00;
        if(mode==English) {
          out+=initial[n/588]; out+=medial[n/28%21]; out+=final[n%28];
        } else {
          push(out,0x1100+n/588);push(out,0x1161+n/28%21);
          if(n%28) push(out,0x11a7+n%28);
        }
        continue;
      }
      if(mode==English && c>=0x3131 && c<=0x3163) {
        out+=c<0x314f?single[c-0x3131]:medial[c-0x314f];continue;
      }
    } else if(mode==Join) {
      if(koreanime::IsChoseong(c)||koreanime::IsJungseong(c)||koreanime::IsJongseong(c)) {
        push(out,composer.InputJaso(c));continue;
      }
      if(koreanime::IsConsonant(c)||koreanime::IsVowel(c)) {
        push(out,composer.Input(c));continue;
      }
    } else if(c<128 && key(c)) {
      bool upper=c>='A' && c<='Z';
      unsigned j=mode==Two?koreanime::JamoForKey(key(c),upper):koreanime::SebeolsikForKey(key(c),upper);
      if(j) {
        if(mode==Two) push(out,composer.Input(j));
        else if(koreanime::IsChoseong(j)||koreanime::IsJungseong(j)||koreanime::IsJongseong(j))
          push(out,composer.InputJaso(j));
        else {push(out,composer.Flush());push(out,j);}
        continue;
      }
    }
    push(out,composer.Flush());out.append(text,from,i-from);
  }
  push(out,composer.Flush());
  return out;
}
}
