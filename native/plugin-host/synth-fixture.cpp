// Unmodified JUCE instrument example for the host integration test.
#include <juce_audio_utils/juce_audio_utils.h>
using namespace juce;
#include "AudioPluginDemo.h"
AudioProcessor* JUCE_CALLTYPE createPluginFilter() { return new JuceDemoPluginAudioProcessor(); }
