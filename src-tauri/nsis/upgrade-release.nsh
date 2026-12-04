; Purpose: require the pinned packaged sidecars for the official release installer.
; Inputs: the release resource inventory and standard ClipEX NSIS hooks.
; Outputs: release-only integrity checks linked into the generated installer.
!define CLIPEX_RELEASE_PAYLOAD
!include "${__FILEDIR__}\upgrade.nsh"
