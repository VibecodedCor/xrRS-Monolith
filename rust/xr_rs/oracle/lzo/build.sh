#!/bin/sh
# Builds the C++ side: the packers and unpackers of LZO as in 8b49064a. The game took the one without checks (rt_lzo1x_d1.cpp),
# damaged data goes to the one with checks (rt_lzo1x_d2.cpp).
set -e
cd "$(dirname "$0")"
OLD=$(../common/old_source.sh)/xrCore
rm -rf gen
mkdir -p gen/src
cp "$OLD"/rt_* "$OLD"/lzo* gen/src/ 2> /dev/null
sed -i 's/\r$//; /#include "stdafx.h"/d; /#pragma hdrstop/d' gen/src/*
for f in rt_lzo1x_1 rt_lzo1x_9x rt_lzo1x_d1 rt_lzo1x_d2 rt_lzo1x_d3 rt_lzo_init; do
	${CXX:-g++} -std=c++17 -O2 -g -w -fpermissive -Igen/src -c -o gen/$f.o gen/src/$f.cpp &
done
${CXX:-g++} -std=c++17 -O2 -g -w -fpermissive -Igen/src -c -o gen/main.o main.cpp
wait
./link.sh
