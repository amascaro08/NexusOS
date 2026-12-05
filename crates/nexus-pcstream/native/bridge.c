// NexusOS — GPL-3.0-only. The Rust session owner serialises start/stop and keeps
// callback/context/config memory alive until upstream cleanup has joined workers.
#include "bridge.h"
#include "Limelight.h"
#include <string.h>
#define NPC_MAX_AU (8u * 1024u * 1024u)
#define NPC_MAX_SEGMENTS 128u
static NpcCallbacks callbacks;
static void event(int kind, int a, int b, int c) {
    if (callbacks.event) callbacks.event(callbacks.context, kind, a, b, c);
}
static void starting(int stage) { event(0, stage, 0, 0); }
static void complete(int stage) { event(1, stage, 0, 0); }
static void failed(int stage, int code) { event(2, stage, code, 0); }
static void connected(void) { event(3, 0, 0, 0); }
static void terminated(int code) { event(4, code, 0, 0); }
static void status(int state) { event(5, state, 0, 0); }
static void rumble(unsigned short controller, unsigned short low, unsigned short high) {
    event(6, controller, low, high);
}
// Never forward upstream diagnostic printf strings (which may include URLs/SDP).
static void silent_log(const char *format, ...) { (void)format; }
static int video_setup(int format, int width, int height, int fps, void *context, int flags) {
    (void)context; (void)flags;
    if (format != VIDEO_FORMAT_H264 || width < 64 || width > 4096 || height < 64 || height > 2160 || fps < 1 || fps > 120) return -1;
    return callbacks.video_setup ? callbacks.video_setup(callbacks.context, width, height, fps) : -1;
}
static int video(PDECODE_UNIT unit) {
    if (!unit || !unit->bufferList || unit->fullLength <= 0 || (size_t)unit->fullLength > NPC_MAX_AU || !callbacks.video) return DR_NEED_IDR;
    NpcSegment segments[NPC_MAX_SEGMENTS];
    size_t count = 0, total = 0;
    for (PLENTRY entry = unit->bufferList; entry; entry = entry->next) {
        if (count == NPC_MAX_SEGMENTS || !entry->data || entry->length <= 0 || (size_t)entry->length > NPC_MAX_AU - total) return DR_NEED_IDR;
        segments[count].data = (const uint8_t *)entry->data;
        segments[count++].length = (size_t)entry->length;
        total += (size_t)entry->length;
    }
    if (total != (size_t)unit->fullLength) return DR_NEED_IDR;
    return callbacks.video(callbacks.context, segments, count, total, unit->rtpTimestamp,
        unit->receiveTimeUs, unit->enqueueTimeUs, unit->presentationTimeUs, unit->frameType == FRAME_TYPE_IDR) == 0 ? DR_OK : DR_NEED_IDR;
}
static int audio_setup(int configuration, const POPUS_MULTISTREAM_CONFIGURATION opus, void *context, int flags) {
    (void)context; (void)flags;
    if (configuration != AUDIO_CONFIGURATION_STEREO || !opus || !callbacks.audio_setup) return -1;
    return callbacks.audio_setup(callbacks.context, opus->sampleRate, opus->channelCount,
        opus->streams, opus->coupledStreams, opus->samplesPerFrame, opus->mapping);
}
static void audio(char *data, int length) {
    if (!callbacks.audio) return;
    if (!data && length == 0) callbacks.audio(callbacks.context, NULL, 0); // Upstream requests Opus PLC.
    else if (data && length > 0 && length <= 65536) callbacks.audio(callbacks.context, (const uint8_t *)data, (size_t)length);
}
uint32_t nexus_pc_abi(void) { return 1; }
uint64_t nexus_pc_clock_us(void) { return LiGetMicroseconds(); }
size_t nexus_pc_config_size(void) { return sizeof(NpcConfig); }
size_t nexus_pc_callbacks_size(void) { return sizeof(NpcCallbacks); }
const char *nexus_pc_launch_parameters(void) { return LiGetLaunchUrlQueryParameters(); }
int nexus_pc_start(const NpcConfig *config, const NpcCallbacks *cb) {
    if (!config || !cb || !cb->context || !config->address || !config->app_version || !config->rtsp_url) return -1;
    callbacks = *cb;
    SERVER_INFORMATION server;
    STREAM_CONFIGURATION stream;
    CONNECTION_LISTENER_CALLBACKS listener;
    DECODER_RENDERER_CALLBACKS renderer;
    AUDIO_RENDERER_CALLBACKS audio_renderer;
    LiInitializeServerInformation(&server);
    LiInitializeStreamConfiguration(&stream);
    LiInitializeConnectionCallbacks(&listener);
    LiInitializeVideoCallbacks(&renderer);
    LiInitializeAudioCallbacks(&audio_renderer);
    server.address = config->address;
    server.serverInfoAppVersion = config->app_version;
    server.rtspSessionUrl = config->rtsp_url;
    server.serverCodecModeSupport = (int)config->codec_modes;
    stream.width = config->width; stream.height = config->height; stream.fps = config->fps;
    stream.bitrate = config->bitrate_kbps; stream.packetSize = 1024;
    stream.streamingRemotely = STREAM_CFG_AUTO;
    stream.audioConfiguration = AUDIO_CONFIGURATION_STEREO;
    stream.supportedVideoFormats = VIDEO_FORMAT_H264;
    stream.colorSpace = COLORSPACE_REC_709; stream.colorRange = COLOR_RANGE_LIMITED;
    stream.encryptionFlags = ENCFLG_ALL;
    memcpy(stream.remoteInputAesKey, config->input_key, 16);
    memcpy(stream.remoteInputAesIv, config->input_iv, 16);
    listener.stageStarting = starting; listener.stageComplete = complete; listener.stageFailed = failed;
    listener.connectionStarted = connected; listener.connectionTerminated = terminated;
    listener.logMessage = silent_log; listener.connectionStatusUpdate = status; listener.rumble = rumble;
    renderer.setup = video_setup; renderer.submitDecodeUnit = video;
    renderer.capabilities = CAPABILITY_DIRECT_SUBMIT;
    audio_renderer.init = audio_setup; audio_renderer.decodeAndPlaySample = audio;
    // Upstream performs its own stop/cleanup on a failed start. No callbacks may
    // outlive this call's failed return, or a successful connection's explicit stop.
    int result = LiStartConnection(&server, &stream, &listener, &renderer, &audio_renderer, NULL, 0, NULL, 0);
    if (result != 0) memset(&callbacks, 0, sizeof(callbacks));
    return result;
}
void nexus_pc_stop(void) { LiStopConnection(); memset(&callbacks, 0, sizeof(callbacks)); }
void nexus_pc_interrupt(void) { LiInterruptConnection(); }
void nexus_pc_request_keyframe(void) { LiRequestIdrFrame(); }
int nexus_pc_controller_arrival(void) {
    return LiSendControllerArrivalEvent(0, 1, LI_CTYPE_XBOX, 0xF7FF, LI_CCAP_RUMBLE);
}
int nexus_pc_controller(uint32_t buttons, uint8_t lt, uint8_t rt, int16_t lx, int16_t ly, int16_t rx, int16_t ry) {
    const int flags[] = { A_FLAG, B_FLAG, X_FLAG, Y_FLAG, UP_FLAG, DOWN_FLAG, LEFT_FLAG, RIGHT_FLAG,
        LB_FLAG, RB_FLAG, PLAY_FLAG, BACK_FLAG, LS_CLK_FLAG, RS_CLK_FLAG, SPECIAL_FLAG };
    int native = 0;
    for (unsigned int i = 0; i < sizeof(flags)/sizeof(flags[0]); ++i) if (buttons & (1u << i)) native |= flags[i];
    return LiSendMultiControllerEvent(0, 1, native, lt, rt, lx, ly, rx, ry);
}
