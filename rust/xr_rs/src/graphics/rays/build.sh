#!/bin/bash
# Compiles rays.hlsl into the .dxil files beside it, which are committed. Needs wine64, and DXC=an unpacked Microsoft.Direct3D.DXC
# of nuget.org. With all variables of a cloud session wine 9 ends at once, so it gets none.
set -e -o pipefail
cd "$(dirname "$0")"
for entry in trace gather smooth move mirror settle; do
	env -i HOME="$HOME" PATH="$PATH" WINEDEBUG=-all wine "$DXC/build/native/bin/x64/dxc.exe" -nologo -WX -T cs_6_5 -E $entry -O3 -Qstrip_debug \
		-Fo $entry.dxil rays.hlsl | tr -d '\r'
done
ls -l ./*.dxil
