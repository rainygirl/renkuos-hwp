// User-defined plain text only. Never persist a selection until the user
// explicitly names it and confirms the quick bar.
BMenu *autoTextMenu = nullptr;
using Phrases = vector<std::pair<string,string>>;
static string PhraseFile() {
  const char *home=getenv("HOME");
  return home ? string(home)+"/config/settings/RenkuHWP-AutoText" : "";
}
static bool ReadPhrases(Phrases &out) {
  string path=PhraseFile(),raw;
  if(path.empty()) return false;
  struct stat st;
  if(stat(path.c_str(),&st)!=0) return errno==ENOENT;
  if(st.st_size>8*1024*1024 || !Read(path,raw) || raw.compare(0,5,"RHAT1")) return false;
  size_t i=5;
  while(i<raw.size()) {
    size_t j=raw.find('\0',i);
    if(j==string::npos || j==i || j-i>96 || out.size()>=512) return false;
    size_t k=raw.find('\0',j+1);
    if(k==string::npos || k==j+1 || k-j>65537) return false;
    out.emplace_back(raw.substr(i,j-i),raw.substr(j+1,k-j-1));
    i=k+1;
  }
  return true;
}
void RefreshPhrases() {
  while(autoTextMenu->CountItems()) delete autoTextMenu->RemoveItem(int32(0));
  autoTextMenu->AddItem(new BMenuItem("선택한 글 등록…",new BMessage('atrg')));
  autoTextMenu->AddItem(new BMenuItem("준말을 본말로 바꾸기",new BMessage('atex')));
  Phrases entries;
  if(!ReadPhrases(entries) || entries.empty()) return;
  auto erase=new BMenu("등록 해제");
  autoTextMenu->AddItem(erase);
  autoTextMenu->AddSeparatorItem();
  for(auto &entry:entries) {
    for(auto menu:{autoTextMenu,erase}) {
      auto msg=new BMessage(menu==erase?'atdl':'atin');
      msg->AddString("abbr",entry.first.c_str());
      menu->AddItem(new BMenuItem(entry.first.c_str(),msg));
    }
  }
}
void Phrase(uint32 what,string name) {
  if(activeBand || paper->cellBlock || (objectTools && !cell)) {
    Alert("본문이나 셀 안에서 사용하세요.");
    return;
  }
  int32 l,h;
  paper->GetSelection(&l,&h);
  if(what=='atrg' && name.empty()) {
    if(l==h || h-l>65536) {Alert("등록할 글을 64 KiB 이내로 선택하세요."); return;}
    OpenQuick(184,"상용구 준말");
    if(quick) quick->status->SetText("사용자 설정에 평문으로 저장됩니다.");
    return;
  }
  Phrases entries;
  if(!ReadPhrases(entries)) {Alert("상용구 목록을 읽지 못했습니다.");return;}
  if(what=='atex') {
    if(l==h) {
      for(auto &entry:entries) {
        int32 n=entry.first.size();
        if(n<=h && entry.first.size()>name.size() && !memcmp(paper->Text()+h-n,entry.first.data(),n))
          name=entry.first;
      }
      l=h-int32(name.size());
    } else name.assign(paper->Text()+l,h-l);
  }
  auto it=std::find_if(entries.begin(),entries.end(),[&](auto &p){return p.first==name;});
  if(what=='atrg') {
    if(name.empty() || name.size()>96 || name.find_first_of(" \n\t\r")!=string::npos || l==h || h-l>65536) {
      Alert("글을 선택하고 공백 없는 준말을 96바이트 이내로 입력하세요.");return;
    }
    string value(paper->Text()+l,h-l);
    if(value.find('\0')!=string::npos) return;
    if(it==entries.end()) {
      if(entries.size()>=512) {Alert("상용구 목록이 가득 찼습니다.");return;}
      entries.emplace_back(name,value);
    } else {
      if((new BAlert("상용구","같은 준말의 본말을 바꿀까요?","취소","바꾸기"))->Go()!=1) return;
      it->second=value;
    }
  } else if(it==entries.end()) {
    Alert("해당 준말이 없습니다.");return;
  } else if(what=='atdl') {
    if((new BAlert("상용구",("‘"+name+"’ 상용구를 지울까요?").c_str(),"취소","지우기"))->Go()!=1) return;
    entries.erase(it);
  } else {
    paper->Select(l,h);
    TextCommand('xsym',it->second.c_str());
    return;
  }
  string data="RHAT1";
  for(auto &p:entries) {data+=p.first;data+='\0';data+=p.second;data+='\0';}
  if(data.size()>8*1024*1024 || !Write(PhraseFile(),data)) {Alert("상용구 목록을 저장하지 못했습니다.");return;}
  CloseQuick();
  RefreshPhrases();
  pageStatus->SetText(what=='atrg'?"상용구를 등록했습니다.":"상용구를 지웠습니다.");
}
