// Only use the playback device. FFmpeg handles codecs and container parsing.
#define MA_NO_ENGINE
#define MA_NO_NODE_GRAPH
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_DECODING
#define MA_NO_ENCODING
#define MA_NO_GENERATION
#define MA_NO_NULL
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"
#include <stdlib.h>

extern void ptvr_audio_render(const void *pcm, unsigned char *out, ma_uint32 frames);

static void render(ma_device *device, void *out, const void *in, ma_uint32 frames) {
    (void)in;
    ptvr_audio_render(device->pUserData, out, frames);
}

void ptvr_audio_close(ma_device *device) {
    ma_device_uninit(device);
    free(device);
}

ma_device *ptvr_audio_open(const void *pcm) {
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_s16;
    config.playback.channels = 2;
    config.sampleRate = 48000;
    config.periodSizeInMilliseconds = 10;
    config.dataCallback = render;
    config.pUserData = (void *)pcm;
    ma_device *device = malloc(sizeof(*device));
    if (!device) return NULL;
    if (ma_device_init(NULL, &config, device) != MA_SUCCESS) {
        free(device);
        return NULL;
    }
    if (ma_device_start(device) != MA_SUCCESS) {
        ptvr_audio_close(device);
        return NULL;
    }
    return device;
}
