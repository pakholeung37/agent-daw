#pragma once
#include <juce_audio_processors_headless/juce_audio_processors_headless.h>
#include <stdexcept>
#if JUCE_MAC
#include <AudioToolbox/AudioToolbox.h>
#endif

// Load the EXS into the same AU instance that will render it. Exporting and
// re-importing ClassInfo can lose sample references on some Apple drum kits.
inline int loadExs(juce::AudioPluginInstance& instance, const juce::String& path) {
#if JUCE_MAC
    struct Handle final : juce::ExtensionsVisitor {
        AudioUnit unit = nullptr;
        void visitAudioUnitClient(const AudioUnitClient& client) override {
            unit = client.getAudioUnitHandle();
        }
    } handle;
    instance.getExtensions(handle);
    if (!handle.unit) throw std::runtime_error("AUSampler handle unavailable");
    if (!juce::File::isAbsolutePath(path) || !juce::File(path).existsAsFile())
        throw std::runtime_error(("EXS file not found: " + path).toStdString());

    AUSamplerInstrumentData data{};
    data.instrumentType = kInstrumentType_EXS24;
    data.fileURL = CFURLCreateFromFileSystemRepresentation(nullptr,
        reinterpret_cast<const UInt8*>(path.toRawUTF8()), path.getNumBytesAsUTF8(), false);
    if (!data.fileURL) throw std::runtime_error("Invalid EXS file URL");
    auto status = AudioUnitSetProperty(handle.unit, kAUSamplerProperty_LoadInstrument,
        kAudioUnitScope_Global, 0, &data, sizeof(data));
    CFRelease(data.fileURL);
    if (status != noErr)
        throw std::runtime_error(("AUSampler EXS load failed (OSStatus " + juce::String(status)
                                   + "): " + path).toStdString());

    CFPropertyListRef state = nullptr;
    UInt32 size = sizeof(state);
    status = AudioUnitGetProperty(handle.unit, kAudioUnitProperty_ClassInfo,
                                  kAudioUnitScope_Global, 0, &state, &size);
    if (status != noErr || !state) throw std::runtime_error("Cannot verify AUSampler state");
    auto refs = static_cast<CFDictionaryRef>(CFDictionaryGetValue(
        static_cast<CFDictionaryRef>(state), CFSTR("file-references")));
    const int count = refs && CFGetTypeID(refs) == CFDictionaryGetTypeID()
        ? static_cast<int>(CFDictionaryGetCount(refs)) : 0;
    CFRelease(state);
    if (count == 0) throw std::runtime_error(("No EXS sample references: " + path).toStdString());
    return count;
#else
    throw std::runtime_error("EXS requires macOS AUSampler");
#endif
}
