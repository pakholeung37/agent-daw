// Use the unmodified JUCE GainPlugin example as a test-only VST3.
#include <juce_audio_processors/juce_audio_processors.h>
using namespace juce;
#include "GainPluginDemo.h"
AudioProcessor* JUCE_CALLTYPE createPluginFilter() { return new GainProcessor(); }
