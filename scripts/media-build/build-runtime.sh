#!/bin/sh
# Responsibility: configure and compile the ClipEX LGPL media runtime for Windows x64.
# Input: a clean FFmpeg source tree, adjacent relocated MSYS2 deps, w64devkit on PATH.
# Output: two stripped tools, shared FFmpeg libraries, and six upstream dependency DLLs.
set -eu
export LC_ALL=C TZ=UTC SOURCE_DATE_EPOCH=1770000000
: "${DEPS_DIR:?native absolute path to the extracted ucrt64 directory}"
: "${RESULT_DIR:?new absolute output directory}"
# Do not bake temporary working paths into av*_configuration() or into PE headers.
export C_INCLUDE_PATH="$DEPS_DIR/include"
export LIBRARY_PATH="$DEPS_DIR/lib"
export PKG_CONFIG_LIBDIR="$DEPS_DIR/lib/pkgconfig"
export PKG_CONFIG_PATH=
# Shared avfilter must link avformat for ametadata (upstream configure omits this dependency).
patch -p1 < "$(dirname "$0")/ffmpeg-ametadata-avformat.patch"
# Build in-tree using relative source paths. Disable all network/device/plug-in paths.
./configure --target-os=mingw32 --arch=x86_64 --prefix=/clipex \
  --disable-autodetect --disable-gpl --disable-nonfree --disable-version3 \
  --enable-shared --disable-static --disable-doc --disable-debug --disable-ffplay \
  --disable-network --disable-hwaccels --disable-devices --enable-indev=lavfi \
  --disable-protocols --enable-protocol=file,pipe,fd,crypto \
  --disable-encoders --enable-encoder=aac,libmp3lame,libopus,libvpx_vp8,libvpx_vp9,mjpeg,png,wrapped_avframe,pcm_s16le,rawvideo \
  --enable-zlib --enable-libdav1d --enable-libmp3lame --enable-libopus --enable-libvpx \
  --disable-filters --enable-filter=aformat,aresample,atrim,ebur128,ametadata,asetnsamples,showwavespic,anull,format,scale,fps,setsar,trim,null,transpose,hflip,vflip,rotate,color,sine,testsrc,testsrc2,buffer,buffersink,abuffer,abuffersink \
  --extra-ldflags=-Wl,--no-insert-timestamp --enable-small
make -j"${BUILD_JOBS:-8}" ffmpeg.exe ffprobe.exe
mkdir -p "$RESULT_DIR"
cp ffmpeg.exe ffprobe.exe libav*/*-[0-9]*.dll libsw*/*-[0-9]*.dll "$RESULT_DIR/"
strip --strip-all "$RESULT_DIR"/*.dll "$RESULT_DIR"/*.exe
for n in libdav1d-7.dll libmp3lame-0.dll libopus-0.dll libvpx-1.dll libwinpthread-1.dll zlib1.dll; do
  cp "$DEPS_DIR/bin/$n" "$RESULT_DIR/"
done
