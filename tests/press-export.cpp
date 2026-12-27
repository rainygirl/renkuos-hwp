// ARM64 regression runner. Build in a copy of the guest link directory.
#define main renku_editor_main
#include "Editor.cpp"
#undef main
int main(int argc,char **argv) {
  for(int n=1;n<argc;n++) {
    string bytes;
    if(!Read(argv[n],bytes))return 1;
    Job j(bytes,0);
    j.op.kind=13;
    if(!j.Execute()) {
      fprintf(stderr,"%s: %s\n",argv[n],j.output.c_str());
      return 2;
    }
    if(!Write(string(argv[n])+".render.pdf",j.output))return 3;
    printf("%s exported\n",argv[n]);fflush(stdout);
  }
  return 0;
}
