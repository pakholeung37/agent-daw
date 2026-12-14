cmake_minimum_required(VERSION 3.22)
project(AgentDAWHost VERSION 0.1 LANGUAGES C CXX)
include(FetchContent)
option(DAW_TEST_PLUGIN "Build the JUCE gain and synth examples as private VST3 test fixtures" OFF)
if(NOT DAW_TEST_PLUGIN)
    set(JUCE_MODULES_ONLY ON CACHE BOOL "" FORCE)
else()
    set(JUCE_MODULES_ONLY OFF CACHE BOOL "" FORCE)
endif()
FetchContent_Declare(JUCE
    URL https://codeload.github.com/juce-framework/JUCE/tar.gz/refs/tags/8.0.12
    URL_HASH SHA256=dec1a8baee5aaec4502b717a421b850e257ab7e9c2efd03766185ec1957cf102
    DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(JUCE)
# Upstream release includes the pinned submodules omitted by GitHub source archives.
function(add_sfizz)
    # sfizz 1.2.3's arm* test assumes 32-bit ARM compiler flags.
    if(CMAKE_SYSTEM_PROCESSOR MATCHES "^(arm64|aarch64)$")
        set(PROJECT_SYSTEM_PROCESSOR aarch64)
    endif()
    set(CMAKE_POLICY_VERSION_MINIMUM 3.5)
    foreach(option IN ITEMS SFIZZ_SHARED SFIZZ_RENDER SFIZZ_JACK ENABLE_LTO)
        set(${option} OFF CACHE BOOL "" FORCE)
    endforeach()
    FetchContent_Declare(sfizz
        URL https://github.com/sfztools/sfizz/releases/download/1.2.3/sfizz-1.2.3.tar.gz
        URL_HASH SHA256=a9339eac7620d7f0f6b44bdfe860680fab73e66efad4b5f15b21198dd9436822
        DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
    FetchContent_MakeAvailable(sfizz)
    # New Clang diagnoses a redundant template qualifier inside bundled atomic_queue.
    if(CMAKE_CXX_COMPILER_ID MATCHES "Clang")
        target_compile_options(sfizz_atomic_queue INTERFACE
            -Wno-missing-template-arg-list-after-template-kw)
    endif()
endfunction()
add_sfizz()
add_executable(daw-plugin-worker main.cpp)
target_compile_features(daw-plugin-worker PRIVATE cxx_std_20)
target_compile_definitions(daw-plugin-worker PRIVATE
    JUCE_PLUGINHOST_VST3=1 JUCE_PLUGINHOST_AU=$<BOOL:${APPLE}>
    JUCE_USE_CURL=0 JUCE_WEB_BROWSER=0 JUCE_STANDALONE_APPLICATION=1)
target_link_libraries(daw-plugin-worker PRIVATE juce::juce_audio_processors_headless sfizz::static)
install(TARGETS daw-plugin-worker RUNTIME DESTINATION . COMPONENT worker)
if(DAW_TEST_PLUGIN)
    juce_add_plugin(HostTestGain FORMATS VST3 COMPANY_NAME "AgentDAW"
        PLUGIN_MANUFACTURER_CODE Adaw PLUGIN_CODE Dgai COPY_PLUGIN_AFTER_BUILD FALSE)
    target_sources(HostTestGain PRIVATE fixture.cpp)
    juce_add_plugin(HostTestSynth FORMATS VST3 COMPANY_NAME "AgentDAW"
        PLUGIN_MANUFACTURER_CODE Adaw PLUGIN_CODE Dsyn IS_SYNTH TRUE
        NEEDS_MIDI_INPUT TRUE COPY_PLUGIN_AFTER_BUILD FALSE)
    target_sources(HostTestSynth PRIVATE synth-fixture.cpp)
    foreach(name IN ITEMS HostTestGain HostTestSynth)
        target_include_directories(${name} PRIVATE "${juce_SOURCE_DIR}/examples/Plugins")
        target_compile_definitions(${name} PUBLIC JUCE_VST3_CAN_REPLACE_VST2=0
            JUCE_USE_CURL=0 JUCE_WEB_BROWSER=0)
    endforeach()
    target_link_libraries(HostTestGain PRIVATE juce::juce_audio_processors)
    target_link_libraries(HostTestSynth PRIVATE juce::juce_audio_utils)
endif()
