# Writes ${out}: the commit ${source} is at and whether its tracked files differ from it,
# or the clean commit ${stamp} when that is set.
if(stamp)
  set(hash ${stamp})
else()
  execute_process(COMMAND git -C ${source} rev-parse HEAD
    OUTPUT_VARIABLE hash OUTPUT_STRIP_TRAILING_WHITESPACE RESULT_VARIABLE failed ERROR_QUIET)
  if(NOT failed)
    execute_process(COMMAND git -C ${source} status --porcelain --untracked-files=no
      OUTPUT_VARIABLE changes COMMAND_ERROR_IS_FATAL ANY)
  endif()
endif()
if(failed)
  set(known false)
  set(dirty false)
  set(bytes 0)
else()
  set(known true)
  if(changes)
    set(dirty true)
  else()
    set(dirty false)
  endif()
  string(SUBSTRING ${hash} 0 16 hash)
  string(REGEX REPLACE "(..)" "0x\\1, " bytes ${hash})
endif()
file(WRITE ${out}.new "#define BUILD_COMMIT_KNOWN ${known}
#define BUILD_COMMIT_DIRTY ${dirty}
#define BUILD_COMMIT {${bytes}}
")
configure_file(${out}.new ${out} COPYONLY)
