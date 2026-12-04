<!-- Purpose: explain the rights and attribution of the pinned Windows media sidecar. -->
<!-- Inputs: FFmpeg LGPL 2.1 and corresponding dependencies. -->
<!-- Outputs: installed third-party notices and pointers to full license texts. -->
# ClipEX Windows x64 media sidecar — third-party notices
The ClipEX application is licensed under the MIT License. The separate FFmpeg
and FFprobe programs and their app-local libraries have their own licenses.
The corresponding source, license texts and build instructions are beside this notice.

FFmpeg 8.1.4 — Copyright (c) the FFmpeg developers.
FFmpeg is licensed under GNU LGPL version 2.1 or later; this build uses LGPL 2.1.
It is built without GPL, version 3 or nonfree components.
Exact upstream source: <https://www.ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz>.
ClipEX invokes the two standalone programs; the FFmpeg libraries are shared DLLs.
You may modify or replace the standalone programs and their shared libraries and
reverse-engineer them to debug such modifications. This notice places no additional
restrictions on exercising rights granted by the accompanying open-source licenses.
You can also select compatible external FFmpeg and FFprobe programs in ClipEX Settings.

Included dependencies (see the corresponding full notices beside this file):
- dav1d 1.5.3 — VideoLAN and dav1d authors, BSD 2-Clause, plus patent notice.
- LAME 3.100 — the LAME developers, GNU LGPL version 2 or later: https://lame.sourceforge.io/.
- libvpx 1.16.0 — the WebM Project authors, BSD 3-Clause, plus patent notice.
- winpthreads 13.0.0.r505.g7d006b2ea — the MinGW-w64 authors, MIT-style/BSD terms.
- Opus 1.6.1 — Xiph.Org Foundation and contributors, BSD 3-Clause, plus patents.
- zlib 1.3.2 — Jean-loup Gailly and Mark Adler, Zlib license.
- MinGW-w64 runtime portions — the MinGW-w64 project; see its runtime notice.

This software is based in part on the work of the Independent JPEG Group.
See FFmpeg-LICENSE.md and the corresponding FFmpeg source archive for upstream
license notices, including notices within libavcodec (such as ac3dec_fixed.c,
ilbcdec.c, jpeg2000htdec.c, speexdec.c and vvc/itx_1d.c) and libavutil (including
fixed_dsp.c and uuid.c). ClipEX did not modify the IJG-derived code.

The original FFmpeg release archive and exact MSYS2 source packages (including
packaging scripts and patches) are included here. BUILD-CONFIG.txt records the
compiled configuration. Run rebuild-runtime.ps1 with its bundled input lock and
shell script. For offline builds supply the exact input archives to its -Cache.
ClipEX is not affiliated with the FFmpeg, VideoLAN, WebM or Xiph.Org projects.
