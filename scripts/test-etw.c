/* Offline EVENT_RECORD fixtures. No driver, capture session or elevation required. */
#define main ak_cap_program_main
#include "../native/ak-cap/ak-cap.c"
#undef main
#include <assert.h>

static void feed(uint64_t media, uint64_t time_us, const uint8_t *data, uint32_t size) {
    uint8_t buf[256] = {0};
    assert(size <= sizeof(buf) - 28);
    put_u32le(buf, 10);
    put_u32le(buf + 4, 10);
    put_u32le(buf + 8, size);
    memcpy(buf + 12, data, size);
    EVENT_RECORD rec = {0};
    rec.EventHeader.ProviderId = GUID_NDIS_PKTCAP;
    rec.EventHeader.EventDescriptor.Id = 1001;
    rec.EventHeader.EventDescriptor.Keyword = 0xc0000000ULL | media | ((media & 0x200000000ULL) ? 0 : 0x100000000ULL);
    rec.EventHeader.TimeStamp.QuadPart = 116444736000000000LL + (int64_t)time_us * 10;
    rec.UserData = buf;
    rec.UserDataLength = (USHORT)(size + 28);
    on_etw_record(&rec);
}

int main(void) {
    FILE *fp = fopen("test.pcapng", "wb");
    assert(fp && write_pcapng_header_ex(fp, 101, false, 0, AK_SNAPLEN));
    ak_pcap_writer_t writer;
    pcap_writer_init(&writer, fp, 48, 0);
    InitializeCriticalSection(&g_etw.lock);
    g_etw.writer = &writer;
    port_filter_parse(&g_etw.ports, "6000-6009,6100-6109", NULL);
    const uint64_t wifi = 0x10000ULL;
    uint8_t eth[54] = {0}, wlan[96] = {0};
    uint8_t *ip = eth + 14;
    eth[12] = 8;
    ip[0] = 0x45; ip[3] = 40; ip[8] = 64; ip[9] = 6;
    ip[12] = 192; ip[14] = 2; ip[15] = 1;
    ip[16] = 192; ip[18] = 2; ip[19] = 2;
    ip[20] = 0xc1; ip[21] = 1; ip[32] = 0x50; ip[33] = 2;
    static const uint8_t snap[] = {0xaa,0xaa,3,0,0,0,8,0};

    wlan[0] = 8; wlan[1] = 1;
    memcpy(wlan + 24, snap, 8);
    ip[22] = 0x17; ip[23] = 0x70; /* 6000 */
    memcpy(wlan + 32, ip, 40);
    feed(wifi, 100, wlan, 76); /* trailing FCS */
    assert(writer.written == 1);
    feed(1, 102, eth, 54);
    assert(writer.written == 1 && g_etw.stats.duplicate == 1);
    feed(1, 103, eth, 54);
    feed(1, 104, eth, 54); /* same-media retransmission */
    assert(writer.written == 3);
    feed(wifi, 90000, wlan, 72); /* outside pairing window */
    assert(writer.written == 4);

    ip[23] = 0xd4; /* 6100 */
    memset(wlan, 0, sizeof(wlan));
    wlan[0] = 0x88; wlan[1] = 2; /* QoS data */
    memcpy(wlan + 26, snap, 8);
    memcpy(wlan + 34, ip, 40);
    feed(1, 100000, eth, 54);
    feed(wifi, 100010, wlan, 74);
    assert(writer.written == 5 && g_etw.stats.duplicate == 2);
    feed(wifi, 100020, wlan, 74);
    assert(writer.written == 6);
    wlan[1] |= 0x40; feed(wifi | 0x200000000ULL, 110000, wlan, 74); /* protected */
    wlan[1] = 2; wlan[24] = 0x80; feed(wifi, 110001, wlan, 74); /* A-MSDU */
    wlan[24] = 0; wlan[26] = 0; feed(wifi, 110002, wlan, 74);
    wlan[26] = 0xaa; wlan[22] = 1; feed(wifi, 110003, wlan, 74);
    wlan[22] = 0; wlan[0] = 0x80; feed(wifi, 110004, wlan, 74);
    wlan[0] = 0x88; wlan[34+23] = 0xde; feed(wifi, 110005, wlan, 74); /* 6110 */
    for (uint32_t len = 1; len < 74; len++) feed(wifi, 120000, wlan, len);
    assert(writer.written == 6);
    memset(wlan, 0, sizeof(wlan));
    wlan[0] = 0x88; wlan[1] = 0x83; /* four-address QoS with HT control */
    memcpy(wlan + 36, snap, 8);
    memcpy(wlan + 44, ip, 40);
    feed(wifi, 200000, wlan, 84);
    assert(writer.written == 7);
    eth[12] = 0x86; eth[13] = 0xdd; ip[0] = 0x60;
    feed(1, 210000, eth, 54);
    assert(writer.written == 7 && g_etw.stats.ipv6 == 1);

    /* A standalone Wi-Fi client handshake must move the app out of waiting. */
    uint8_t *client = wlan + 44;
    client[3] = 52;
    client[27] = 1;
    client[33] = 0x18;
    client[43] = 4; /* body length */
    client[47] = 5; /* c2s:5 */
    feed(wifi, 220000, wlan, 96);
    assert(writer.written == 8);

    /* Reverse IPs and ports for a real receive-path TCP response (s2c:6). */
    client[15] = 2; client[19] = 1;
    client[20] = 0x17; client[21] = 0xd4;
    client[22] = 0xc1; client[23] = 1;
    client[47] = 6;
    feed(wifi | 0x200000000ULL, 230000, wlan, 96);
    assert(g_etw.stats.path[1].protected_frames == 1);
    assert(g_etw.stats.path[1].parsed == 1 && g_etw.stats.path[1].matched == 1);
    assert(g_etw.stats.path[0].fragment && g_etw.stats.path[0].aggregate && g_etw.stats.path[0].snap);
    cap_runtime_t runtime = {0};
    runtime.status_w = L"status.json";
    runtime.log_w = L"capture.log";
    etw_report_stats(&runtime);
    rt_write_status(&runtime, "running", "test");
    assert(g_etw.stats.written == 9 && g_etw.stats.matched == 11);
    pcap_writer_close(&writer, true);
    DeleteCriticalSection(&g_etw.lock);
    return 0;
}
