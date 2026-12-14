// One job per process. Control files keep plugin stdout away from runtime IPC.
#include <juce_audio_processors_headless/juce_audio_processors_headless.h>
#include "sfz.h"
#include "exs.h"
#include <algorithm>
#include <fstream>
#include <stdexcept>
#include <vector>
using namespace juce;

namespace {
constexpr int blockSize = 512, rate = 48000;

void check(bool condition, const String& message) {
    if (!condition) throw std::runtime_error(message.toStdString());
}

var object() { return var(new DynamicObject()); }
String idOf(const PluginDescription& d) {
    return d.pluginFormatName == "AudioUnit" ? d.fileOrIdentifier
        : d.fileOrIdentifier + "#" + String::toHexString(d.uniqueId);
}

var summary(const PluginDescription& d) {
    auto row = object();
    row.getDynamicObject()->setProperty("id", idOf(d));
    row.getDynamicObject()->setProperty("format", d.pluginFormatName);
    row.getDynamicObject()->setProperty("name", d.name);
    row.getDynamicObject()->setProperty("kind", d.isInstrument ? "instrument" : "effect");
    return row;
}

// Only resolve entries in the host's installed catalog. Projects cannot supply search roots.
struct Catalog {
    AudioPluginFormatManager formats;
    std::vector<PluginDescription> units;
    StringArray bundles;
    AudioPluginFormat* vst = nullptr;

    Catalog() {
        addHeadlessDefaultFormatsToManager(formats);
        for (auto* f : formats.getFormats()) {
            auto paths = f->getDefaultLocationsToSearch();
            if (f->getName() == "VST3") {
                vst = f;
                auto extra = SystemStats::getEnvironmentVariable("DAW_VST3_PATH", {});
                if (extra.isNotEmpty()) paths.addPath(FileSearchPath(extra));
                bundles = f->searchPathsForPlugins(paths, true, false);
                bundles.removeDuplicates(false);
            } else if (f->getName() == "AudioUnit") {
                for (auto& id : f->searchPathsForPlugins(paths, false, false)) {
                    if (!(id.startsWith("AudioUnit:Synths/") || id.startsWith("AudioUnit:Effects/")))
                        continue;
                    PluginDescription d;
                    d.pluginFormatName = f->getName();
                    d.fileOrIdentifier = id;
                    d.name = f->getNameOfPluginFromIdentifier(id);
                    d.isInstrument = id.startsWith("AudioUnit:Synths/");
                    units.push_back(d);
                }
            }
        }
    }

    var list() const {
        auto result = object();
        Array<var> rows, paths;
        for (auto& d : units) rows.add(summary(d));
        for (auto& path : bundles) paths.add(path);
        result.getDynamicObject()->setProperty("plugins", rows);
        result.getDynamicObject()->setProperty("bundles", paths);
        return result;
    }

    void probe(const String& path) {
        check(vst && bundles.contains(path), "Unregistered VST3 bundle: " + path);
        OwnedArray<PluginDescription> found;
        vst->findAllTypesForFile(found, path);
        check(!found.isEmpty(), "Cannot scan VST3 bundle: " + path);
        for (auto* d : found) units.push_back(*d);
    }

    PluginDescription resolve(const String& id) {
        if (!id.startsWith("AudioUnit:")) {
            const auto path = id.upToLastOccurrenceOf("#", false, false);
            if (bundles.contains(path)) probe(path);
        }
        for (auto& d : units) if (idOf(d) == id) return d;
        throw std::runtime_error(("Plugin not found: " + id).toStdString());
    }
};

struct Processor {
    PluginDescription desc;
    std::unique_ptr<AudioPluginInstance> instance;
    int latency = 0;

    Processor(Catalog& catalog, const var& config) : desc(catalog.resolve(config["id"].toString())) {
        String error;
        instance = catalog.formats.createPluginInstance(desc, rate, blockSize, error);
        check(instance != nullptr, "Could not load " + desc.name + ": " + error);
        auto& p = *instance;
        p.setNonRealtime(true);
        auto state = config["state"].toString();
        if (state.isNotEmpty()) {
            MemoryOutputStream stream;
            check(Base64::convertFromBase64(stream, state) && stream.getDataSize() > 0, "Invalid plugin state");
            p.setStateInformation(stream.getData(), static_cast<int>(stream.getDataSize()));
        }
        p.disableNonMainBuses();
        auto layout = p.getBusesLayout();
        check(!layout.outputBuses.isEmpty(), "Plugin has no output");
        layout.outputBuses.set(0, AudioChannelSet::stereo());
        if (!layout.inputBuses.isEmpty()) layout.inputBuses.set(0, AudioChannelSet::stereo());
        p.setBusesLayout(layout);
        check(p.getMainBusNumOutputChannels() == 2 && (desc.isInstrument || p.getTotalNumOutputChannels() == 2)
              && (p.getTotalNumInputChannels() == 2 || (desc.isInstrument && p.getTotalNumInputChannels() == 0)),
              "Plugin requires an unsupported bus layout: " + desc.name + " in " + String(p.getTotalNumInputChannels()) + " out " + String(p.getTotalNumOutputChannels()));
        p.setRateAndBufferSizeDetails(rate, blockSize);
        p.prepareToPlay(rate, blockSize);
        if (auto* values = config["parameters"].getDynamicObject()) {
            for (auto& pair : values->getProperties()) {
                auto key = pair.name.toString();
                auto value = static_cast<double>(pair.value);
                check(value >= 0 && value <= 1, "Expected normalized parameter " + key);
                bool set = false;
                for (int i = 0; i < p.getParameters().size(); ++i) {
                    auto* param = p.getHostedParameter(i);
                    if (param && param->getParameterID() == key) {
                        param->setValueNotifyingHost(static_cast<float>(value));
                        set = true;
                        break;
                    }
                }
                check(set, "Unknown parameter " + key + " on " + desc.name);
            }
        }
        latency = p.getLatencySamples();
        check(latency >= 0 && latency < rate * 60, "Unsupported latency");
    }
    ~Processor() { instance->releaseResources(); }

    var describe(bool capture) const {
        auto result = summary(desc);
        auto* out = result.getDynamicObject();
        out->setProperty("latency_frames", latency);
        out->setProperty("tail_seconds", instance->getTailLengthSeconds());
        auto d = instance->getPluginDescription();
        out->setProperty("vendor", d.manufacturerName);
        out->setProperty("version", d.version);
        Array<var> parameters;
        for (int i = 0; i < instance->getParameters().size(); ++i) {
            auto* param = instance->getHostedParameter(i);
            if (!param) continue;
            auto entry = object();
            auto* row = entry.getDynamicObject();
            row->setProperty("id", param->getParameterID());
            row->setProperty("name", param->getName(256));
            row->setProperty("unit", param->getLabel());
            row->setProperty("value", param->getValue());
            row->setProperty("default", param->getDefaultValue());
            row->setProperty("text", param->getCurrentValueAsText());
            parameters.add(entry);
        }
        out->setProperty("parameters", parameters);
        if (capture) {
            MemoryBlock data;
            instance->getStateInformation(data);
            check(data.getSize() > 0, "Plugin returned no state");
            out->setProperty("state", Base64::toBase64(data.getData(), data.getSize()));
        }
        return result;
    }
};

std::unique_ptr<Processor> exsInstrument(Catalog& catalog, const String& path, int& references) {
#if JUCE_MAC
    auto slot = object();
    slot.getDynamicObject()->setProperty("id", "AudioUnit:Synths/aumu,samp,appl");
    auto processor = std::make_unique<Processor>(catalog, slot);
    references = loadExs(*processor->instance, path);
    return processor;
#else
    throw std::runtime_error("EXS requires macOS AUSampler");
#endif
}

var render(Catalog& catalog, const var& job) {
    const auto frames = static_cast<int64>(job["frames"]);
    std::unique_ptr<Processor> synth;
    std::unique_ptr<Sfz> sfz;
    std::vector<std::unique_ptr<Processor>> effects;
    int64 delay = 0;
    if (job["instrument"]["sfz"].isString()) {
        sfz = std::make_unique<Sfz>(job["instrument"]["sfz"].toString(), rate, blockSize);
    } else if (job["instrument"]["exs"].isString()) {
        int references = 0;
        synth = exsInstrument(catalog, job["instrument"]["exs"].toString(), references);
        delay = synth->latency;
    } else if (job["instrument"].isObject()) {
        synth = std::make_unique<Processor>(catalog, job["instrument"]);
        check(synth->desc.isInstrument, "Instrument slot requires an instrument");
        delay = synth->latency;
    }
    if (auto* chain = job["effects"].getArray()) {
        for (auto& slot : *chain) {
            auto& fx = effects.emplace_back(std::make_unique<Processor>(catalog, slot));
            check(!fx->desc.isInstrument, "Insert slot requires an effect");
            delay += fx->latency;
        }
    }
    std::ifstream dry("dry.f32", std::ios::binary);
    std::ofstream wet("wet.f32", std::ios::binary);
    check(dry && wet, "Missing audio streams");
    auto* events = job["events"].getArray();
    check(events != nullptr && frames > 0, "Invalid render job");
    auto* tempos = job["tempos"].getArray();
    int cursor = 0, tempoCursor = 0;
    const auto dryDelay = synth ? synth->latency : 0;
    ScopedNoDenormals noDenormals;
    juce::AudioBuffer<float> audio(2, blockSize);
    const int channels = synth ? synth->instance->getTotalNumOutputChannels() : 2;
    juce::AudioBuffer<float> instrumentAudio(channels, blockSize);
    float interleaved[2 * blockSize];
    for (int64 start = 0; start < frames + delay; start += blockSize) {
        const int n = int(std::min<int64>(blockSize, frames + delay - start));
        audio.setSize(2, n, false, false, true);
        audio.clear();
        MidiBuffer midi;
        if (sfz && tempos) {
            while (tempoCursor < tempos->size()) {
                auto& change = tempos->getReference(tempoCursor);
                auto time = static_cast<int64>(change[0]);
                if (time >= start + n) break;
                sfz->tempo(int(time - start), 60000000.0 / double(change[1]));
                ++tempoCursor;
            }
        }
        if (synth || sfz) {
            while (cursor < events->size()) {
                auto& event = events->getReference(cursor);
                auto time = static_cast<int64>(event[0]);
                if (time >= start + n) break;
                const uint8 data[] = {uint8(int(event[1])), uint8(int(event[2])), uint8(int(event[3]))};
                if (sfz) sfz->send(int(time - start), data[0], data[1], data[2]);
                else midi.addEvent(data, (data[0] & 0xf0) == 0xc0 ? 2 : 3, int(time - start));
                ++cursor;
            }
        }
        if (sfz) {
            sfz->render(audio);
        } else if (synth) {
            instrumentAudio.setSize(channels, n, false, false, true);
            instrumentAudio.clear();
            synth->instance->processBlock(instrumentAudio, midi);
            for (int ch = 0; ch < 2; ++ch)
                audio.copyFrom(ch, 0, instrumentAudio, ch, 0, n);
        }

        // Delay the parallel dry stream by instrument latency, then trim the full chain.
        const auto from = std::max<int64>(start, dryDelay);
        const auto to = std::min<int64>(start + n, dryDelay + frames);
        if (to > from) {
            dry.read(reinterpret_cast<char*>(interleaved), (to - from)*2*sizeof(float));
            check(dry.good(), "Truncated dry stream");
            for (int i = 0; i < to - from; ++i)
                for (int c = 0; c < 2; ++c)
                    audio.addSample(c, int(from - start) + i, interleaved[i*2+c]);
        }
        for (auto& fx : effects) {
            midi.clear();
            fx->instance->processBlock(audio, midi);
        }
        const auto skip = int(std::clamp<int64>(delay - start, 0, n));
        for (int i = skip; i < n; ++i)
            for (int c = 0; c < 2; ++c)
                interleaved[(i-skip)*2+c] = audio.getSample(c,i);
        wet.write(reinterpret_cast<const char*>(interleaved), (n-skip)*2*sizeof(float));
    }
    wet.close();
    check(wet.good(), "Failed writing plugin audio");
    return var(delay);
}

var dispatch(const var& job) {
    const auto op = job["op"].toString();
    if (op == "describe_sfz") return Sfz(job["path"].toString(), rate, blockSize).describe();
    Catalog catalog;
    if (op == "describe_exs") {
        int references = 0;
        const auto path = job["path"].toString();
        auto sampler = exsInstrument(catalog, path, references);
        auto result = object();
        result.getDynamicObject()->setProperty("sample_references", references);
        result.getDynamicObject()->setProperty("path", path);
        result.getDynamicObject()->setProperty("engine", sampler->desc.name);
        return result;
    }
    if (op == "list") return catalog.list();
    if (op == "probe") {
        catalog.units.clear();
        catalog.probe(job["path"].toString());
        auto result = catalog.list();
        return result["plugins"];
    }
    if (op == "describe") return Processor(catalog, job["plugin"]).describe(bool(job["capture"]));
    if (op == "render") return render(catalog, job);
    throw std::runtime_error("Unknown worker operation");
}
}

int main() {
    MessageManager::getInstance();
    auto response = object();
    const auto root = File::getCurrentWorkingDirectory();
    try {
        auto job = JSON::parse(root.getChildFile("request.json"));
        response.getDynamicObject()->setProperty("result", dispatch(job));
    } catch (const std::exception& ex) {
        response.getDynamicObject()->setProperty("error", String::fromUTF8(ex.what()));
    }
    const auto saved = root.getChildFile("response.json").replaceWithText(JSON::toString(response));
    DeletedAtShutdown::deleteAll();
    MessageManager::deleteInstance();
    return saved ? 0 : 1;
}
