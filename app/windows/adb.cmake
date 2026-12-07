# adb embarqué : l'USB Android marche sans installer les outils Android.
#
# Au premier build, les platform-tools Windows de Google sont téléchargés dans le
# dossier de build, puis adb.exe et ses deux DLL sont copiés à côté de
# phone-to-webcam.exe, où le moteur Rust les cherche en premier.
#
# -DPTW_EMBARQUER_ADB=OFF pour ne pas les embarquer ; -DPTW_PLATFORM_TOOLS=<dossier>
# pour utiliser des platform-tools déjà présents (pas de téléchargement).

option(PTW_EMBARQUER_ADB "Copier adb.exe à côté de l'application" ON)
set(PTW_PLATFORM_TOOLS_URL
  "https://dl.google.com/android/repository/platform-tools-latest-windows.zip"
  CACHE STRING "Archive des platform-tools Windows")
set(PTW_PLATFORM_TOOLS "" CACHE PATH "Dossier platform-tools existant (évite le téléchargement)")

set(PTW_FICHIERS_ADB adb.exe AdbWinApi.dll AdbWinUsbApi.dll)

function(ptw_preparer_adb dossier_build resultat)
  if(PTW_PLATFORM_TOOLS)
    set(${resultat} "${PTW_PLATFORM_TOOLS}" PARENT_SCOPE)
    return()
  endif()
  set(dossier "${dossier_build}/platform-tools")
  if(NOT EXISTS "${dossier}/adb.exe")
    set(archive "${dossier_build}/platform-tools-windows.zip")
    message(STATUS "Téléchargement des platform-tools Android (adb)...")
    file(DOWNLOAD "${PTW_PLATFORM_TOOLS_URL}" "${archive}" STATUS etat TLS_VERIFY ON)
    list(GET etat 0 code)
    if(NOT code EQUAL 0)
      list(GET etat 1 erreur)
      message(WARNING "adb non embarqué (téléchargement impossible : ${erreur}). "
        "L'USB utilisera l'adb du SDK Android s'il est installé.")
      file(REMOVE "${archive}")
      set(${resultat} "" PARENT_SCOPE)
      return()
    endif()
    # L'archive contient un dossier platform-tools/.
    file(ARCHIVE_EXTRACT INPUT "${archive}" DESTINATION "${dossier_build}")
    file(REMOVE "${archive}")
  endif()
  set(${resultat} "${dossier}" PARENT_SCOPE)
endfunction()

if(PTW_EMBARQUER_ADB)
  ptw_preparer_adb("${CMAKE_BINARY_DIR}" PTW_DOSSIER_ADB)
  if(PTW_DOSSIER_ADB)
    foreach(f ${PTW_FICHIERS_ADB})
      install(FILES "${PTW_DOSSIER_ADB}/${f}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
        COMPONENT Runtime)
    endforeach()
    if(EXISTS "${PTW_DOSSIER_ADB}/NOTICE.txt")
      install(FILES "${PTW_DOSSIER_ADB}/NOTICE.txt" DESTINATION "${INSTALL_BUNDLE_DATA_DIR}"
        RENAME "adb-NOTICE.txt" COMPONENT Runtime)
    endif()
  endif()
endif()
