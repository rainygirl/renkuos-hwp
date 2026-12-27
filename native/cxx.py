#!/usr/bin/env python3
"""Compile the Haiku-specific timezone adapter with the guest's GCC."""
import os,sys,subprocess,shlex
if '-o' not in sys.argv or 'src/implementation.cc' not in sys.argv:
    os.execvp('clang++',['clang++',*sys.argv[1:]])
args=shlex.split(os.environ['HAIKU_SSH'])
data=subprocess.check_output(['tar','-cf','-','src/implementation.cc'])
command='set -e; d=$(mktemp -d); cd "$d"; tar xf -; g++ -O2 -fPIC -std=c++11 -c src/implementation.cc -o tz.o; cat tz.o'
with open(sys.argv[sys.argv.index('-o')+1],'wb') as dst:
    subprocess.run([*args,command],input=data,stdout=dst,check=True)
