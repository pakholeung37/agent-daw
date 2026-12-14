#pragma once
#include <juce_audio_processors_headless/juce_audio_processors_headless.h>
#include <sfizz.hpp>
#include <stdexcept>

// A fresh, single-channel synth per track. Let sfizz resolve includes, samples,
// keyswitches and controller mappings relative to the original SFZ file.
class Sfz {
    sfz::Sfizz synth;

public:
    Sfz(const juce::String& path, int rate, int blockSize) {
        if (!juce::File::isAbsolutePath(path) || !juce::File(path).existsAsFile())
            throw std::runtime_error(("SFZ file not found: " + path).toStdString());
        synth.setSampleRate(static_cast<float>(rate));
        synth.setSamplesPerBlock(blockSize);
        if (!synth.loadSfzFile(path.toStdString()) || synth.getNumRegions() <= 0)
            throw std::runtime_error(("No playable SFZ regions. Check the map and sample files: " + path).toStdString());
        synth.enableFreeWheeling();
        synth.playbackState(0, 1);
    }

    juce::var describe() const {
        juce::var result(new juce::DynamicObject());
        auto* row = result.getDynamicObject();
        row->setProperty("regions", synth.getNumRegions());
        row->setProperty("groups", synth.getNumGroups());
        row->setProperty("preloaded_samples", static_cast<juce::int64>(synth.getNumPreloadedSamples()));
        auto labels = [](const auto& entries) {
            juce::Array<juce::var> items;
            for (const auto& [number, text] : entries) {
                juce::var item(new juce::DynamicObject());
                item.getDynamicObject()->setProperty("number", static_cast<int>(number));
                item.getDynamicObject()->setProperty("label", juce::String::fromUTF8(text.c_str()));
                items.add(item);
            }
            return items;
        };
        row->setProperty("keys", labels(synth.getKeyLabels()));
        row->setProperty("controllers", labels(synth.getCCLabels()));
        juce::Array<juce::var> unknown;
        for (const auto& s : synth.getUnknownOpcodes())
            unknown.add(juce::String::fromUTF8(s.c_str()));
        row->setProperty("unknown_opcodes", unknown);
        return result;
    }

    void send(int offset, int status, int a, int b) {
        switch (status & 0xf0) {
            case 0x80: synth.noteOff(offset, a, b); break;
            case 0x90: synth.noteOn(offset, a, b); break;
            case 0xb0: synth.cc(offset, a, b); break;
            case 0xc0: synth.programChange(offset, a); break;
            case 0xe0: synth.pitchWheel(offset, a + (b << 7) - 8192); break;
            default: throw std::runtime_error("Unsupported SFZ MIDI message");
        }
    }

    void tempo(int offset, double bpm) {
        synth.bpmTempo(offset, static_cast<float>(bpm));
    }

    void render(juce::AudioBuffer<float>& audio) {
        float* channels[] = {audio.getWritePointer(0), audio.getWritePointer(1)};
        synth.renderBlock(channels, audio.getNumSamples());
    }
};
