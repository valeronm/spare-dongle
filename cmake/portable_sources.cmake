get_filename_component(_portable_src "${CMAKE_CURRENT_LIST_DIR}/../src" ABSOLUTE)

set(SPARE_DONGLE_PORTABLE_SOURCES
  ${_portable_src}/blink.c
  ${_portable_src}/bootcount.c
  ${_portable_src}/bootinfo.c
  ${_portable_src}/btlist.c
  ${_portable_src}/btpair.c
  ${_portable_src}/btpolicy.c
  ${_portable_src}/btseen.c
  ${_portable_src}/chanpick.c
  ${_portable_src}/chanwatch.c
  ${_portable_src}/hidchan.c
  ${_portable_src}/hidpp.c
  ${_portable_src}/history.c
  ${_portable_src}/hostpair.c
  ${_portable_src}/link.c
  ${_portable_src}/noise.c
  ${_portable_src}/nuphy.c
  ${_portable_src}/pairwin.c
  ${_portable_src}/protocol.c
  ${_portable_src}/radiogap.c
  ${_portable_src}/rcvtable.c
  ${_portable_src}/receiver.c
  ${_portable_src}/reports.c
  ${_portable_src}/survey.c
  ${_portable_src}/unifying.c
  ${_portable_src}/unifying_pairing.c)
