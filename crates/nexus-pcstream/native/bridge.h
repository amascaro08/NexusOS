// NexusOS — GPL-3.0-only. Narrow ABI around the pinned Moonlight transport.
#pragma once
#include <stdint.h>
#include <stddef.h>
typedef struct {
    const char *address, *app_version, *rtsp_url;
    uint32_t codec_modes;
    int32_t width, height, fps, bitrate_kbps;
    uint8_t input_key[16], input_iv[16];
} NpcConfig;
typedef struct { const uint8_t *data; size_t length; } NpcSegment;
typedef struct {
    void *context;
    int (*video_setup)(void *, int, int, int);
    int (*video)(void *, const NpcSegment *, size_t, size_t, uint32_t, uint64_t, uint64_t, uint64_t, int);
    int (*audio_setup)(void *, int, int, int, int, int, const uint8_t *);
    void (*audio)(void *, const uint8_t *, size_t);
    void (*event)(void *, int, int, int, int);
} NpcCallbacks;
uint32_t nexus_pc_abi(void);
uint64_t nexus_pc_clock_us(void);
size_t nexus_pc_config_size(void);
size_t nexus_pc_callbacks_size(void);
int nexus_pc_start(const NpcConfig *, const NpcCallbacks *);
void nexus_pc_stop(void);
void nexus_pc_interrupt(void);
int nexus_pc_controller(uint32_t, uint8_t, uint8_t, int16_t, int16_t, int16_t, int16_t);
int nexus_pc_controller_arrival(void);
void nexus_pc_request_keyframe(void);
const char *nexus_pc_launch_parameters(void);
