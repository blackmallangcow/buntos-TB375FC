// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * LK 값 합치기(tb375fc_merge_lk, 설치기·복구 설계안 3.1절 (2))의 단위 시험. run.sh가 builtin-dtb.py로 고친 setup.c에서
 * 넣은 코드만 떠서 extracted.c로 두고, 커널 함수 흉내(kshim.h)와 커널 작업 트리의 libfdt로 함께 컴파일한다.
 * 내장 트리와 LK 트리는 시험마다 libfdt로 만든다. 모양은 기기의 것을 줄였다: 내장 트리는 보드 dts와 gen_dts.py가 만든
 * mblock-* 노드, LK 트리는 gen_dts.py가 읽는 자리(/consys@18000000, /wifi@18000000, /soc/gpueb@13c00000 등).
 * 보는 것:
 * - 기준 기기(LK 값 = 내장 값): 합친 트리가 내장 트리와 노드·속성까지 같다. 지금 기기에서 아무것도 바뀌지 않아야 한다
 * - 다른 기기(메모리 12 GiB, 예약 영역이 하나 빠지고 하나 늘고 wifi 자리가 옮김, 펌웨어 주소·퓨즈 사본이 다름):
 *   합친 트리가 LK 값을 갖고 기준 기기의 mblock-*이 하나도 남지 않으며 wifi의 memory-region이 새 자리를 가리킨다
 * - 기기 값이 없는 내장 트리: wifi에 새 phandle을 주고 겹치지 않는다
 * - 실패마다 NULL과 경고 하나, 내장 트리는 그대로: 값이 없거나 길이가 틀림, 셀 수, 너무 많은 예약 영역, 이름 겹침,
 *   버퍼가 모자람, 깨진 머리. 실패 뒤의 합치기도 처음처럼 된다
 * 바뀐 곳(2026-12-11): 부팅 모드(/chosen atag,boot). 보통(0)이 아니면 LK가 connsys·GPUEB를 비울 수 있다
 * - 복구(2), 기기에서 뜬 모양(#381): emi-addr이 4바이트 0, wifi memory-region 없음, connsys·wifi 예약 영역 없음,
 *   GPUEB는 채움. 메모리·예약 영역·퓨즈 사본·GPUEB는 LK 것이 되고 consys·wifi·bluetooth만 꺼진다
 * - 복구(2), connsys·GPUEB 둘 다 빈 모양(가정): 메모리·예약 영역·퓨즈 사본은 LK 것이 되고,
 *   consys·wifi·bluetooth·gpufreq·gpu가 꺼지며, 꺼진 묶음은 보드 dts의 값(emi-addr 0, GPUEB 메모리·wifi
 *   memory-region 없음)으로 돌아가고 가리킬 곳 없는 phandle이 남지 않는다. 없는 것과 0은 같게 다룬다
 * - 꺼진 채 충전(8·9): connsys만 꺼지고 GPUEB 값은 LK 것이 된다
 * - 보통이 아닌 모드라도 LK가 채운 묶음은 보통처럼 맞춰 보고 합친다(기준 기기 값이면 내장 트리와 같다)
 * - 실패: 보통 부팅이나 모드를 모를 때 비거나 0인 묶음, 반만 찬 묶음(GPUEB 주소만, emi만 있고 wifi 자리 없음),
 *   길이가 틀린 값, 예약 영역이 하나도 없음
 */
#include "kshim.h"
#include "extracted.c"

static int failures;

#define CHECK(cond, ...)                                           \
	do {                                                       \
		if (!(cond)) {                                     \
			failures++;                                \
			printf("    실패: " __VA_ARGS__);              \
			printf("  (%s:%d)\n", __FILE__, __LINE__); \
		}                                                  \
	} while (0)

#define TREE_SIZE 0x8000
#define LK_SIZE 0x20000 /* 합칠 버퍼보다 큰 퓨즈 사본을 담을 만큼 */
static u8 builtin[TREE_SIZE] __attribute__((aligned(8)));
static u8 lk[LK_SIZE] __attribute__((aligned(8)));
static u8 builtin_before[TREE_SIZE];

struct carve {
	const char *lk_name; /* LK의 이름(밑줄, 대문자 그대로) */
	const char *name;    /* gen_dts.py가 만든 이름 */
	u64 addr, size;
	int nomap, wifi;
};

/* 기기의 일부. 순서를 일부러 섞었다(LK는 주소 차례로 두지 않는다) */
static const struct carve ref[] = {
	{ "mblock-24-tee_reserved", "mblock-24-tee-reserved@70000000", 0x70000000, 0x5000000, 1, 0 },
	{ "mblock-1-aee_debug_kinfo", "mblock-1-aee-debug-kinfo@48080000", 0x48080000, 0x10000, 1, 0 },
	{ "mblock-38-shared_dma_pool-wifi_reserve_memory_dma", "mblock-38-shared-dma-pool-wifi-reserve-memory-dma@8d900000",
	  0x8d900000, 0x1400000, 1, 1 },
	{ "mblock-5-aee_lk", "mblock-5-aee-lk@7e000000", 0x7e000000, 0x800000, 0, 0 },
	{ "mblock-37-consys_emi_reserved", "mblock-37-consys-emi-reserved@8cc00000", 0x8cc00000, 0xd00000, 1, 0 },
};
#define NREF (int)(sizeof(ref) / sizeof(ref[0]))

/* 다른 기기: tee가 없고 gz가 늘고 wifi가 옮겼다 */
static const struct carve other[] = {
	{ "mblock-1-aee_debug_kinfo", "mblock-1-aee-debug-kinfo@48080000", 0x48080000, 0x10000, 1, 0 },
	{ "mblock-38-shared_dma_pool-wifi_reserve_memory_dma", "mblock-38-shared-dma-pool-wifi-reserve-memory-dma@2c0000000",
	  0x2c0000000ULL, 0x1400000, 1, 1 },
	{ "mblock-5-aee_lk", "mblock-5-aee-lk@7e000000", 0x7e000000, 0x800000, 0, 0 },
	{ "mblock-29-GZ_Reserved", "mblock-29-gz-reserved@60000000", 0x60000000, 0x2000000, 1, 0 },
	{ "mblock-37-consys_emi_reserved", "mblock-37-consys-emi-reserved@8cc00000", 0x8cc00000, 0xd00000, 1, 0 },
};
#define NOTHER (int)(sizeof(other) / sizeof(other[0]))

/* 바뀐 곳(2026-12-11): 복구 모드(2)의 다른 기기. LK가 connsys·GPUEB를 올리지 않아 wifi·consys 자리가 없다 */
static const struct carve rec[] = {
	{ "mblock-1-aee_debug_kinfo", "mblock-1-aee-debug-kinfo@48080000", 0x48080000, 0x10000, 1, 0 },
	{ "mblock-5-aee_lk", "mblock-5-aee-lk@7e000000", 0x7e000000, 0x800000, 0, 0 },
	{ "mblock-29-GZ_Reserved", "mblock-29-gz-reserved@60000000", 0x60000000, 0x2000000, 1, 0 },
};
#define NREC (int)(sizeof(rec) / sizeof(rec[0]))

/* 꺼진 채 충전(8·9)의 다른 기기: connsys 자리만 없다 */
static const struct carve chg[] = {
	{ "mblock-1-aee_debug_kinfo", "mblock-1-aee-debug-kinfo@48080000", 0x48080000, 0x10000, 1, 0 },
	{ "mblock-5-aee_lk", "mblock-5-aee-lk@7e000000", 0x7e000000, 0x800000, 0, 0 },
	{ "mblock-43-me_gpueb_shared", "mblock-43-me-gpueb-shared@2a0000000", 0x2a0000000ULL, 0x200000, 1, 0 },
};
#define NCHG (int)(sizeof(chg) / sizeof(chg[0]))

#define REF_EMI 0x8cc00000ULL
#define REF_GPUEB_ADDR 0x7fe70000ULL
#define REF_GPUEB_SIZE 0x180000ULL
#define WIFI_PHANDLE 0x40 /* 내장 트리의 wifi_dma (dtc가 준 값처럼) */
#define LK_WIFI_PHANDLE 0x123

static void must(int err, const char *what)
{
	if (err < 0) {
		printf("    시험 트리를 만들지 못했다: %s: %s\n", what, fdt_strerror(err));
		exit(2);
	}
}

static int node(void *fdt, const char *parent, const char *name)
{
	int off = fdt_path_offset(fdt, parent);

	must(off, parent);
	off = fdt_add_subnode(fdt, off, name);
	must(off, name);
	return off;
}

static int at(void *fdt, const char *path)
{
	int off = fdt_path_offset(fdt, path);

	must(off, path);
	return off;
}

static void reg(void *fdt, int off, u64 addr, u64 size)
{
	fdt64_t r[2] = { cpu_to_fdt64(addr), cpu_to_fdt64(size) };

	must(fdt_setprop(fdt, off, "reg", r, sizeof(r)), "reg");
}

static void cells(void *fdt, int off, u32 a, u32 s)
{
	must(fdt_setprop_u32(fdt, off, "#address-cells", a), "#address-cells");
	must(fdt_setprop_u32(fdt, off, "#size-cells", s), "#size-cells");
}

static void u64prop(void *fdt, const char *path, const char *name, u64 v)
{
	must(fdt_setprop_u64(fdt, at(fdt, path), name, v), name);
}

static void devinfo(void *fdt, const char *path, int len, u8 fill)
{
	u8 *v;

	must(fdt_setprop_placeholder(fdt, at(fdt, path), "atag,devinfo", len, (void **)&v), "atag,devinfo");
	memset(v, fill, len);
}

struct builtin_opts {
	int device_values; /* gen_dts.py가 넣은 기기 값(mblock-*, wifi memory-region, 퓨즈 사본)이 있다 */
	int no_consys, no_reserved;
};

/* 내장 트리: 보드 dts + test-stage + gen_dts.py의 기준 기기 값 */
static void make_builtin(const struct builtin_opts *o)
{
	void *f = builtin;
	int off;

	memset(builtin, 0, sizeof(builtin));
	must(fdt_create_empty_tree(f, TREE_SIZE), "빈 트리");
	cells(f, 0, 2, 2);
	must(fdt_setprop_string(f, 0, "model", "Lenovo TB375FC"), "model");
	node(f, "/", "chosen");
	must(fdt_setprop_string(f, at(f, "/chosen"), "bootargs", "console=tty0 root=PARTLABEL=buntos"), "bootargs");
	if (o->device_values)
		devinfo(f, "/chosen", 0x200, 0x11);
	off = node(f, "/", "memory@40000000");
	must(fdt_setprop_string(f, off, "device_type", "memory"), "device_type");
	reg(f, at(f, "/memory@40000000"), 0x40000000, 0x200000000ULL);
	if (!o->no_reserved) {
		off = node(f, "/", "reserved-memory");
		cells(f, off, 2, 2);
		must(fdt_setprop_empty(f, at(f, "/reserved-memory"), "ranges"), "ranges");
		off = node(f, "/reserved-memory", "framebuffer@fc16f000");
		reg(f, off, 0xfc16f000, 0x3e90000);
		must(fdt_setprop_empty(f, at(f, "/reserved-memory/framebuffer@fc16f000"), "no-map"), "no-map");
		off = node(f, "/reserved-memory", "ramoops@48090000");
		must(fdt_setprop_string(f, off, "compatible", "ramoops"), "compatible");
		reg(f, at(f, "/reserved-memory/ramoops@48090000"), 0x48090000, 0xe0000);
		for (int i = 0; o->device_values && i < NREF; i++) {
			char path[128];

			off = node(f, "/reserved-memory", ref[i].name);
			snprintf(path, sizeof(path), "/reserved-memory/%s", ref[i].name);
			if (ref[i].wifi)
				must(fdt_setprop_string(f, off, "compatible", "shared-dma-pool"), "compatible");
			reg(f, at(f, path), ref[i].addr, ref[i].size);
			if (ref[i].nomap)
				must(fdt_setprop_empty(f, at(f, path), "no-map"), "no-map");
			if (ref[i].wifi)
				must(fdt_setprop_u32(f, at(f, path), "phandle", WIFI_PHANDLE), "phandle");
		}
	}
	off = node(f, "/", "soc");
	cells(f, off, 2, 2);
	/* 다른 phandle이 있는 노드: 새 phandle이 이것과 겹치면 안 된다 */
	off = node(f, "/soc", "pinctrl@10005000");
	must(fdt_setprop_u32(f, off, "phandle", 0x77), "phandle");
	off = node(f, "/soc", "wifi@18000000");
	must(fdt_setprop_string(f, off, "compatible", "mediatek,mt6897-wifi"), "compatible");
	/* 바뀐 곳(2026-12-11): test-stage.dtsi처럼 켜 둔다. 복구·충전 모드에서 끄는지 본다 */
	must(fdt_setprop_string(f, at(f, "/soc/wifi@18000000"), "status", "okay"), "status");
	if (o->device_values)
		must(fdt_setprop_u32(f, at(f, "/soc/wifi@18000000"), "memory-region", WIFI_PHANDLE), "memory-region");
	if (!o->no_consys) {
		off = node(f, "/soc", "consys@18001000");
		must(fdt_setprop_string(f, off, "compatible", "mediatek,mt6897-consys"), "compatible");
		u64prop(f, "/soc/consys@18001000", "emi-addr", o->device_values ? REF_EMI : 0);
		must(fdt_setprop_string(f, at(f, "/soc/consys@18001000"), "status", "okay"), "status");
	}
	off = node(f, "/soc", "bluetooth@18800000");
	must(fdt_setprop_string(f, off, "compatible", "mediatek,mt6897-bluetooth"), "compatible");
	must(fdt_setprop_string(f, at(f, "/soc/bluetooth@18800000"), "status", "okay"), "status");
	off = node(f, "/soc", "gpu@13000000");
	must(fdt_setprop_string(f, off, "compatible", "mediatek,mt6897-mali"), "compatible");
	must(fdt_appendprop_string(f, at(f, "/soc/gpu@13000000"), "compatible", "arm,mali-valhall-csf"), "compatible");
	must(fdt_setprop_string(f, at(f, "/soc/gpu@13000000"), "status", "okay"), "status");
	off = node(f, "/soc", "gpueb@13c2fd1c");
	must(fdt_setprop_string(f, off, "compatible", "mediatek,mt6897-gpufreq"), "compatible");
	u64prop(f, "/soc/gpueb@13c2fd1c", "gpueb_mem_addr", o->device_values ? REF_GPUEB_ADDR : 0);
	u64prop(f, "/soc/gpueb@13c2fd1c", "gpueb_mem_size", o->device_values ? REF_GPUEB_SIZE : 0);
	must(fdt_setprop_string(f, at(f, "/soc/gpueb@13c2fd1c"), "status", "okay"), "status");
	must(fdt_pack(f), "pack");
	memcpy(builtin_before, builtin, sizeof(builtin));
}

struct lk_opts {
	const struct carve *carves;
	int n;
	u64 mem_size, emi, gpueb_addr, gpueb_size;
	int devinfo_len;
	u8 devinfo_fill;
	/* 망가뜨리기 */
	int no_emi, short_gpueb, mem_reg_len, no_memory, size_cells, no_wifi_region, wifi_without_phandle;
	int extra_carves;  /* 이름이 다른 예약 영역을 이만큼 더한다 */
	int twin;          /* 바뀐 이름이 겹치는 예약 영역을 하나 더한다 */
	/* 바뀐 곳(2026-12-11): 부팅 모드와 LK가 비운 묶음 */
	u32 bootmode;      /* /chosen atag,boot의 모드 */
	int no_atag_boot;  /* atag,boot가 없다(모드를 모름) */
	int short_atag_boot; /* atag,boot가 8바이트뿐이다 */
	int no_gpueb;      /* gpueb_mem_addr·size가 없다 */
	int half_gpueb;    /* gpueb_mem_addr만 있다 */
	int zero_emi, zero_gpueb; /* 값은 있는데 0이다 */
	int short_emi;     /* emi-addr가 4바이트다 */
	int emi_cell0;     /* emi-addr가 4바이트 0이다(복구 모드의 LK, #381에서 봄) */
	int wifi_on_size_only; /* wifi memory-region이 크기만 있는 예약 영역(8바이트 reg)을 가리킨다 */
};

static void make_lk(const struct lk_opts *o)
{
	void *f = lk;
	int off;

	memset(lk, 0, sizeof(lk));
	must(fdt_create_empty_tree(f, LK_SIZE), "빈 트리");
	cells(f, 0, 2, o->size_cells ? (u32)o->size_cells : 2);
	node(f, "/", "chosen");
	off = at(f, "/chosen");
	must(fdt_setprop_u64(f, off, "kaslr-seed", 0x1234), "kaslr-seed");
	/* 바뀐 곳(2026-12-11): LK처럼 세 번째 32비트 칸(리틀 엔디언)에 부팅 모드를 둔다 */
	if (!o->no_atag_boot) {
		u8 boot[12] = { 0x0c, 0, 0, 0, 0x02, 0x00, 0x41, 0x54 };

		boot[8] = o->bootmode & 0xff;
		boot[9] = (o->bootmode >> 8) & 0xff;
		boot[10] = (o->bootmode >> 16) & 0xff;
		boot[11] = (o->bootmode >> 24) & 0xff;
		must(fdt_setprop(f, at(f, "/chosen"), "atag,boot", boot, o->short_atag_boot ? 8 : 12), "atag,boot");
	}
	devinfo(f, "/chosen", o->devinfo_len ? o->devinfo_len : 0x200, o->devinfo_fill ? o->devinfo_fill : 0x11);
	if (!o->no_memory) {
		off = node(f, "/", "memory");
		must(fdt_setprop_string(f, off, "device_type", "memory"), "device_type");
		if (o->mem_reg_len) {
			u8 junk[64] = { 0 };

			must(fdt_setprop(f, at(f, "/memory"), "reg", junk, o->mem_reg_len), "reg");
		} else {
			reg(f, at(f, "/memory"), 0x40000000, o->mem_size ? o->mem_size : 0x200000000ULL);
		}
	}
	off = node(f, "/", "reserved-memory");
	cells(f, off, 2, 2);
	/* gen_dts.py가 건너뛰는 둘과 8바이트 reg */
	off = node(f, "/reserved-memory", "mblock-14-framebuffer");
	reg(f, off, 0xfc16f000, 0x3e90000);
	off = node(f, "/reserved-memory", "mblock-2-pstore");
	reg(f, off, 0x48090000, 0xe0000);
	off = node(f, "/reserved-memory", "mblock-50-size_only");
	must(fdt_setprop_u64(f, off, "reg", 0x1000), "reg");
	if (o->wifi_on_size_only)
		must(fdt_setprop_u32(f, at(f, "/reserved-memory/mblock-50-size_only"), "phandle", LK_WIFI_PHANDLE), "phandle");
	for (int i = 0; i < o->n; i++) {
		char path[128];

		snprintf(path, sizeof(path), "/reserved-memory/%s", o->carves[i].lk_name);
		off = node(f, "/reserved-memory", o->carves[i].lk_name);
		reg(f, off, o->carves[i].addr, o->carves[i].size);
		if (o->carves[i].nomap)
			must(fdt_setprop_empty(f, at(f, path), "no-map"), "no-map");
		if (o->carves[i].wifi && !o->wifi_without_phandle)
			must(fdt_setprop_u32(f, at(f, path), "phandle", LK_WIFI_PHANDLE), "phandle");
	}
	for (int i = 0; i < o->extra_carves; i++) {
		char name[32];

		snprintf(name, sizeof(name), "mblock-9%d-extra", i);
		off = node(f, "/reserved-memory", name);
		reg(f, off, 0x100000000ULL + (u64)i * 0x1000, 0x1000);
	}
	if (o->twin) {
		/* "mblock-5-aee_lk"와 바뀐 이름이 같다 */
		off = node(f, "/reserved-memory", "mblock-5-AEE_LK");
		reg(f, off, 0x7e000000, 0x1000);
	}
	off = node(f, "/", "wifi@18000000");
	if (!o->no_wifi_region)
		must(fdt_setprop_u32(f, off, "memory-region", LK_WIFI_PHANDLE), "memory-region");
	off = node(f, "/", "consys@18000000");
	if (o->short_emi)
		must(fdt_setprop_u32(f, off, "emi-addr", 0x8cc00000), "emi-addr");
	else if (o->emi_cell0)
		must(fdt_setprop_u32(f, off, "emi-addr", 0), "emi-addr");
	else if (o->zero_emi)
		u64prop(f, "/consys@18000000", "emi-addr", 0);
	else if (!o->no_emi)
		u64prop(f, "/consys@18000000", "emi-addr", o->emi ? o->emi : REF_EMI);
	off = node(f, "/", "soc");
	cells(f, off, 2, 2);
	off = node(f, "/soc", "gpueb@13c00000");
	if (!o->no_gpueb)
		u64prop(f, "/soc/gpueb@13c00000", "gpueb_mem_addr",
			o->zero_gpueb ? 0 : o->gpueb_addr ? o->gpueb_addr : REF_GPUEB_ADDR);
	if (o->short_gpueb)
		must(fdt_setprop_u32(f, at(f, "/soc/gpueb@13c00000"), "gpueb_mem_size", 0x18), "gpueb_mem_size");
	else if (!o->no_gpueb && !o->half_gpueb)
		u64prop(f, "/soc/gpueb@13c00000", "gpueb_mem_size",
			o->zero_gpueb ? 0 : o->gpueb_size ? o->gpueb_size : REF_GPUEB_SIZE);
	must(fdt_pack(f), "pack");
}

/* 트리를 "경로|속성|값(16진)" 줄들로 펴서 줄 차례로 늘어놓는다. 노드·속성의 차례는 보지 않는다.
 * 퓨즈 사본(atag,devinfo)은 기기 식별자라 값 대신 길이만 적는다(값은 따로 memcmp로 맞댄다) */
struct flat {
	char **v;
	int n, cap;
};

static void add_line(struct flat *f, char *l)
{
	if (f->n == f->cap) {
		f->cap = f->cap ? f->cap * 2 : 256;
		f->v = realloc(f->v, f->cap * sizeof(*f->v));
		if (!f->v)
			abort();
	}
	f->v[f->n++] = l;
}

static void flatten(struct flat *f, const void *fdt, int off, const char *path)
{
	int p, child;

	fdt_for_each_property_offset(p, fdt, off) {
		const char *name;
		int len, n;
		const u8 *v = fdt_getprop_by_offset(fdt, p, &name, &len);
		size_t size = strlen(path) + strlen(name) + 2 * (size_t)len + 32;
		char *l = malloc(size);

		if (!l)
			abort();
		n = snprintf(l, size, "%s|%s|", path, name);
		if (!strcmp(name, "atag,devinfo"))
			snprintf(l + n, size - n, "<%d bytes>", len);
		else
			for (int i = 0; i < len; i++)
				n += snprintf(l + n, size - n, "%02x", v[i]);
		add_line(f, l);
	}
	if (fdt_first_property_offset(fdt, off) < 0) { /* 속성 없는 노드도 남긴다 */
		char *l = malloc(strlen(path) + 2);

		if (!l)
			abort();
		sprintf(l, "%s|", path);
		add_line(f, l);
	}
	fdt_for_each_subnode(child, fdt, off) {
		char sub[512];

		snprintf(sub, sizeof(sub), "%s/%s", strcmp(path, "/") ? path : "", fdt_get_name(fdt, child, NULL));
		flatten(f, fdt, child, sub);
	}
}

static int cmp(const void *a, const void *b)
{
	return strcmp(*(char *const *)a, *(char *const *)b);
}

static void flat_tree(struct flat *f, const void *fdt)
{
	memset(f, 0, sizeof(*f));
	flatten(f, fdt, 0, "/");
	qsort(f->v, f->n, sizeof(*f->v), cmp);
}

static void flat_free(struct flat *f)
{
	for (int i = 0; i < f->n; i++)
		free(f->v[i]);
	free(f->v);
}

/* 두 트리의 다른 줄 수. show만큼 보인다("-" a에만, "+" b에만, 160자로 자른다) */
static int tree_diff(const void *a, const void *b, int show)
{
	struct flat x, y;
	int i = 0, j = 0, diff = 0;

	flat_tree(&x, a);
	flat_tree(&y, b);
	while (i < x.n || j < y.n) {
		int c = i >= x.n ? 1 : j >= y.n ? -1 : strcmp(x.v[i], y.v[j]);

		if (!c) {
			i++, j++;
			continue;
		}
		if (diff++ < show)
			printf("    %c %.160s\n", c < 0 ? '-' : '+', c < 0 ? x.v[i] : y.v[j]);
		if (c < 0)
			i++;
		else
			j++;
	}
	flat_free(&x);
	flat_free(&y);
	return diff;
}

static int same_tree(const void *a, const void *b)
{
	return tree_diff(a, b, 4) == 0;
}

static void reset(void)
{
	shim_warns = shim_infos = 0;
}

/* 속성 값은 4바이트 정렬이라 64비트로 바로 읽지 않는다 */
static u64 get64(const void *fdt, const char *path, const char *name, int idx)
{
	int len;
	const u8 *v = fdt_getprop(fdt, fdt_path_offset(fdt, path), name, &len);

	return v && len >= (idx + 1) * 8 ? get_unaligned_be64(v + idx * 8) : 0;
}

static void test_reference_device(void)
{
	struct builtin_opts b = { .device_values = 1 };
	struct lk_opts l = { .carves = ref, .n = NREF };
	void *m;

	puts("  기준 기기: LK 값이 내장 값과 같으면 합친 트리도 내장 트리와 같다");
	reset();
	make_builtin(&b);
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m == tb375fc_fdt, "합치지 못했다");
	if (!m)
		return;
	CHECK(fdt_check_header(m) == 0, "합친 트리의 머리가 깨졌다");
	CHECK(same_tree(builtin, m), "합친 트리가 내장 트리와 다르다");
	CHECK(fdt_totalsize(m) < TB375FC_FDT_SIZE, "줄이지 않았다(fdt_pack)");
	CHECK(shim_infos == 1 && shim_warns == 0, "알림 %d, 경고 %d", shim_infos, shim_warns);
	CHECK(!memcmp(builtin, builtin_before, sizeof(builtin)), "내장 트리를 고쳤다");
}

static void test_other_device(void)
{
	struct builtin_opts b = { .device_values = 1 };
	struct lk_opts l = { .carves = other, .n = NOTHER, .mem_size = 0x300000000ULL, .emi = 0x2b0000000ULL,
			     .gpueb_addr = 0x2a0000000ULL, .gpueb_size = 0x200000, .devinfo_len = 0x300, .devinfo_fill = 0x5a };
	const char *names[NOTHER + 2];
	int child, i = 0, wifi, len;
	u64 prev = 0;
	const fdt32_t *ph;
	const u8 *dv;
	void *m;

	puts("  다른 기기: 메모리 12 GiB, 예약 영역이 바뀌고 wifi가 옮겼다");
	reset();
	make_builtin(&b);
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m != NULL, "합치지 못했다");
	if (!m)
		return;
	CHECK(get64(m, "/memory@40000000", "reg", 1) == 0x300000000ULL, "메모리 크기");
	CHECK(get64(m, "/soc/consys@18001000", "emi-addr", 0) == 0x2b0000000ULL, "connsys emi-addr");
	CHECK(get64(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_addr", 0) == 0x2a0000000ULL &&
	      get64(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_size", 0) == 0x200000, "GPUEB 메모리");
	dv = fdt_getprop(m, fdt_path_offset(m, "/chosen"), "atag,devinfo", &len);
	CHECK(dv && len == 0x300 && dv[0] == 0x5a && dv[len - 1] == 0x5a, "퓨즈 사본");
	CHECK(!strcmp(fdt_getprop(m, fdt_path_offset(m, "/chosen"), "bootargs", NULL), "console=tty0 root=PARTLABEL=buntos"),
	      "bootargs가 바뀌었다");
	CHECK(fdt_getprop(m, fdt_path_offset(m, "/chosen"), "kaslr-seed", NULL) == NULL, "범위 밖의 /chosen 값을 옮겼다");

	/* 예약 영역: 새 mblock-*이 주소 차례로 앞에, 보드의 둘이 뒤에. 기준 기기의 tee는 없다 */
	fdt_for_each_subnode(child, m, fdt_path_offset(m, "/reserved-memory")) {
		if (i < NOTHER + 2)
			names[i] = fdt_get_name(m, child, NULL);
		i++;
	}
	CHECK(i == NOTHER + 2, "예약 영역 %d개", i);
	for (int k = 0; k < NOTHER && k < i; k++) {
		char path[128];
		int found = 0;

		CHECK(!strncmp(names[k], "mblock-", 7), "앞의 %d번째가 mblock-이 아니다: %s", k, names[k]);
		snprintf(path, sizeof(path), "/reserved-memory/%s", names[k]);
		CHECK(get64(m, path, "reg", 0) > prev, "주소 차례가 아니다: %s", names[k]);
		prev = get64(m, path, "reg", 0);
		for (int j = 0; j < NOTHER; j++) {
			if (strcmp(other[j].name, names[k]))
				continue;
			found = 1;
			CHECK(get64(m, path, "reg", 0) == other[j].addr && get64(m, path, "reg", 1) == other[j].size, "%s reg", path);
			CHECK(!!fdt_getprop(m, fdt_path_offset(m, path), "no-map", NULL) == other[j].nomap, "%s no-map", path);
		}
		CHECK(found, "LK에 없는 예약 영역: %s", names[k]);
	}
	/* 보드의 둘은 차례와 상관없이 뒤에 남는다 */
	CHECK(i >= NOTHER + 2 &&
	      ((!strcmp(names[NOTHER], "framebuffer@fc16f000") && !strcmp(names[NOTHER + 1], "ramoops@48090000")) ||
	       (!strcmp(names[NOTHER], "ramoops@48090000") && !strcmp(names[NOTHER + 1], "framebuffer@fc16f000"))),
	      "보드의 framebuffer·ramoops를 잃었다");
	CHECK(fdt_path_offset(m, "/reserved-memory/mblock-24-tee-reserved@70000000") < 0, "기준 기기의 예약 영역이 남았다");
	CHECK(fdt_path_offset(m, "/reserved-memory/mblock-50-size-only@1000") < 0, "8바이트 reg를 옮겼다");

	/* wifi: memory-region이 옮긴 자리를 가리키고 phandle은 내장 트리의 것 */
	ph = fdt_getprop(m, fdt_path_offset(m, "/soc/wifi@18000000"), "memory-region", &len);
	CHECK(ph && len == 4 && fdt32_to_cpu(*ph) == WIFI_PHANDLE, "wifi memory-region");
	wifi = fdt_node_offset_by_phandle(m, WIFI_PHANDLE);
	CHECK(wifi >= 0 && !strcmp(fdt_get_name(m, wifi, NULL), "mblock-38-shared-dma-pool-wifi-reserve-memory-dma@2c0000000"),
	      "phandle이 가리키는 노드");
	CHECK(wifi >= 0 && fdt_node_check_compatible(m, wifi, "shared-dma-pool") == 0, "wifi 자리에 shared-dma-pool이 없다");
	CHECK(shim_infos == 1 && shim_warns == 0, "알림 %d, 경고 %d", shim_infos, shim_warns);
	CHECK(!memcmp(builtin, builtin_before, sizeof(builtin)), "내장 트리를 고쳤다");
}

static void test_generic_builtin(void)
{
	struct builtin_opts b = { .device_values = 0 };
	struct builtin_opts full = { .device_values = 1 };
	struct lk_opts l = { .carves = ref, .n = NREF };
	static u8 from_generic[TREE_SIZE];
	const fdt32_t *ph;
	u32 p = 0;
	void *m;

	puts("  기기 값이 없는 내장 트리: wifi에 새 phandle을 주고, 결과는 기기 값이 있는 내장 트리와 phandle만 다르다");
	reset();
	make_builtin(&b);
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m != NULL, "합치지 못했다");
	if (!m)
		return;
	ph = fdt_getprop(m, fdt_path_offset(m, "/soc/wifi@18000000"), "memory-region", NULL);
	if (ph)
		p = fdt32_to_cpu(*ph);
	CHECK(p && p != 0x77 && p != (u32)-1, "새 phandle %#x", p);
	CHECK(fdt_node_offset_by_phandle(m, p) == fdt_path_offset(m, "/reserved-memory/" "mblock-38-shared-dma-pool-wifi-reserve-memory-dma@8d900000"),
	      "새 phandle이 wifi 자리를 가리키지 않는다");
	CHECK(fdt_node_offset_by_phandle(m, 0x77) == fdt_path_offset(m, "/soc/pinctrl@10005000"), "다른 phandle이 흔들렸다");

	/* phandle 값을 기준 기기 것으로 바꾸면 기기 값이 든 내장 트리와 같아야 한다 */
	memcpy(from_generic, m, fdt_totalsize(m));
	must(fdt_open_into(from_generic, from_generic, sizeof(from_generic)), "open");
	must(fdt_setprop_u32(from_generic, fdt_path_offset(from_generic, "/soc/wifi@18000000"), "memory-region", WIFI_PHANDLE), "mr");
	must(fdt_setprop_u32(from_generic, fdt_node_offset_by_phandle(from_generic, p), "phandle", WIFI_PHANDLE), "ph");
	make_builtin(&full);
	CHECK(same_tree(builtin, from_generic), "기기 값 없는 트리에서 합친 것이 gen_dts.py의 결과와 다르다");
}

/* 바뀐 곳(2026-12-11): 노드의 status. 없으면 켜진 것("okay")으로 본다 */
static const char *status_of(const void *fdt, const char *path)
{
	int off = fdt_path_offset(fdt, path);
	const char *v = off < 0 ? NULL : fdt_getprop(fdt, off, "status", NULL);

	return off < 0 ? "(없음)" : v ? v : "okay";
}

static int has_prop(const void *fdt, const char *path, const char *name)
{
	int off = fdt_path_offset(fdt, path);

	return off >= 0 && fdt_getprop(fdt, off, name, NULL) != NULL;
}

/* memory-region이 가리킬 곳 없는 phandle을 가진 노드 수 */
static int dangling(const void *fdt)
{
	int off, bad = 0;

	for (off = fdt_next_node(fdt, -1, NULL); off >= 0; off = fdt_next_node(fdt, off, NULL)) {
		int len;
		const fdt32_t *p = fdt_getprop(fdt, off, "memory-region", &len);

		for (int i = 0; p && i < len / 4; i++)
			if (fdt_node_offset_by_phandle(fdt, fdt32_to_cpu(p[i])) < 0) {
				printf("    가리킬 곳 없는 memory-region: %s\n", fdt_get_name(fdt, off, NULL));
				bad++;
			}
	}
	return bad;
}

/* 예약 영역의 mblock-* 이름들이 carves의 것과 꼭 같은지(수와 이름, reg) */
static int carveouts_are(const void *m, const struct carve *carves, int n)
{
	int child, seen = 0, ok = 1;

	fdt_for_each_subnode(child, m, fdt_path_offset(m, "/reserved-memory")) {
		const char *nm = fdt_get_name(m, child, NULL);
		int found = 0;

		if (strncmp(nm, "mblock-", 7))
			continue;
		seen++;
		for (int j = 0; j < n; j++) {
			char path[128];

			if (strcmp(carves[j].name, nm))
				continue;
			found = 1;
			snprintf(path, sizeof(path), "/reserved-memory/%s", nm);
			if (get64(m, path, "reg", 0) != carves[j].addr || get64(m, path, "reg", 1) != carves[j].size ||
			    !!has_prop(m, path, "no-map") != carves[j].nomap || has_prop(m, path, "phandle") ||
			    has_prop(m, path, "compatible"))
				ok = 0, printf("    %s의 속성이 LK와 다르다\n", nm);
		}
		if (!found)
			ok = 0, printf("    LK에 없는 예약 영역: %s\n", nm);
	}
	if (seen != n)
		printf("    mblock-* %d개, LK는 %d개\n", seen, n);
	return ok && seen == n;
}

static void test_bootmode_of(void)
{
	struct lk_opts l = { .carves = ref, .n = NREF, .bootmode = 8 };

	puts("  부팅 모드: atag,boot의 세 번째 칸, 없거나 짧으면 모름(U32_MAX)");
	make_lk(&l);
	CHECK(tb375fc_lk_bootmode_of(lk) == 8, "모드 8을 읽지 못했다: %u", tb375fc_lk_bootmode_of(lk));
	l.bootmode = 0x01020304;
	make_lk(&l);
	CHECK(tb375fc_lk_bootmode_of(lk) == 0x01020304, "리틀 엔디언: %#x", tb375fc_lk_bootmode_of(lk));
	l.no_atag_boot = 1;
	make_lk(&l);
	CHECK(tb375fc_lk_bootmode_of(lk) == U32_MAX, "atag,boot 없음: %u", tb375fc_lk_bootmode_of(lk));
	l.no_atag_boot = 0, l.short_atag_boot = 1;
	make_lk(&l);
	CHECK(tb375fc_lk_bootmode_of(lk) == U32_MAX, "8바이트 atag,boot: %u", tb375fc_lk_bootmode_of(lk));
}

/*
 * 복구 모드에서 합친 트리를 본다. 다른 기기 값(메모리 12 GiB, 퓨즈 사본 0x5a)이 들어갔는지와 꺼진 노드.
 * 바뀐 곳(2026-12-11): gpueb가 1이면 GPUEB는 LK 값(0x2a0000000, 0x200000)으로 합쳐지고 켜져 있어야 한다
 */
static void check_recovery(const void *m, const char *what, const struct carve *carves, int n, int gpueb)
{
	const u8 *dv;
	int len;

	CHECK(get64(m, "/memory@40000000", "reg", 1) == 0x300000000ULL, "%s: 메모리 크기", what);
	dv = fdt_getprop(m, fdt_path_offset(m, "/chosen"), "atag,devinfo", &len);
	CHECK(dv && len == 0x300 && dv[0] == 0x5a && dv[len - 1] == 0x5a, "%s: 퓨즈 사본", what);
	CHECK(carveouts_are(m, carves, n), "%s: 예약 영역이 LK의 것이 아니다", what);
	CHECK(fdt_path_offset(m, "/reserved-memory/framebuffer@fc16f000") >= 0 &&
	      fdt_path_offset(m, "/reserved-memory/ramoops@48090000") >= 0, "%s: 보드의 framebuffer·ramoops를 잃었다", what);
	CHECK(!strcmp(status_of(m, "/soc/consys@18001000"), "disabled"), "%s: consys가 %s", what, status_of(m, "/soc/consys@18001000"));
	CHECK(!strcmp(status_of(m, "/soc/wifi@18000000"), "disabled"), "%s: wifi가 %s", what, status_of(m, "/soc/wifi@18000000"));
	CHECK(!strcmp(status_of(m, "/soc/bluetooth@18800000"), "disabled"), "%s: bluetooth가 %s", what,
	      status_of(m, "/soc/bluetooth@18800000"));
	CHECK(!strcmp(status_of(m, "/soc/gpueb@13c2fd1c"), gpueb ? "okay" : "disabled"), "%s: gpufreq가 %s", what,
	      status_of(m, "/soc/gpueb@13c2fd1c"));
	CHECK(!strcmp(status_of(m, "/soc/gpu@13000000"), gpueb ? "okay" : "disabled"), "%s: gpu가 %s", what,
	      status_of(m, "/soc/gpu@13000000"));
	/* 꺼진 묶음은 보드 dts의 값으로: emi-addr 0, GPUEB 메모리와 wifi memory-region 없음 */
	CHECK(has_prop(m, "/soc/consys@18001000", "emi-addr") && get64(m, "/soc/consys@18001000", "emi-addr", 0) == 0,
	      "%s: emi-addr가 0이 아니다", what);
	if (gpueb)
		CHECK(get64(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_addr", 0) == 0x2a0000000ULL &&
		      get64(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_size", 0) == 0x200000, "%s: GPUEB 메모리가 LK 것이 아니다", what);
	else
		CHECK(!has_prop(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_addr") && !has_prop(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_size"),
		      "%s: 기준 기기의 GPUEB 메모리가 남았다", what);
	CHECK(!has_prop(m, "/soc/wifi@18000000", "memory-region"), "%s: wifi memory-region이 남았다", what);
	CHECK(dangling(m) == 0, "%s: 가리킬 곳 없는 phandle", what);
	CHECK(fdt_node_offset_by_phandle(m, WIFI_PHANDLE) < 0, "%s: 기준 기기의 wifi 자리 phandle이 남았다", what);
	/* 상관없는 것은 그대로 */
	CHECK(fdt_node_offset_by_phandle(m, 0x77) == fdt_path_offset(m, "/soc/pinctrl@10005000"), "%s: 다른 phandle이 흔들렸다", what);
	CHECK(!strcmp(fdt_getprop(m, fdt_path_offset(m, "/chosen"), "bootargs", NULL), "console=tty0 root=PARTLABEL=buntos"),
	      "%s: bootargs가 바뀌었다", what);
	CHECK(shim_infos == 1 && shim_warns == 0, "%s: 알림 %d, 경고 %d", what, shim_infos, shim_warns);
	CHECK(!memcmp(builtin, builtin_before, sizeof(builtin)), "%s: 내장 트리를 고쳤다", what);
}

static void test_recovery_mode(void)
{
	struct builtin_opts b = { .device_values = 1 };
	struct lk_opts l = { .carves = rec, .n = NREC, .bootmode = 2, .mem_size = 0x300000000ULL, .devinfo_len = 0x300,
			     .devinfo_fill = 0x5a, .no_emi = 1, .no_gpueb = 1, .no_wifi_region = 1 };
	static u8 absent[TREE_SIZE];
	void *m;

	/* 바뀐 곳(2026-12-11): #381에서 뜬 복구 모드 LK 트리의 모양 */
	struct lk_opts real = { .carves = chg, .n = NCHG, .bootmode = 2, .mem_size = 0x300000000ULL, .devinfo_len = 0x300,
				.devinfo_fill = 0x5a, .emi_cell0 = 1, .no_wifi_region = 1, .gpueb_addr = 0x2a0000000ULL,
				.gpueb_size = 0x200000 };

	puts("  복구 모드(2), 기기에서 뜬 모양: emi-addr 4바이트 0, wifi 자리 없음, GPUEB 채움 → connsys만 끈다");
	reset();
	make_builtin(&b);
	make_lk(&real);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m != NULL, "합치지 못했다");
	if (m)
		check_recovery(m, "기기 모양", chg, NCHG, 1);

	puts("  복구 모드(2), 다른 기기: connsys·GPUEB 값이 없어도 메모리·예약 영역·퓨즈 사본은 합치고 쓰는 노드를 끈다");
	reset();
	make_builtin(&b);
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m == tb375fc_fdt, "합치지 못했다");
	if (!m)
		return;
	check_recovery(m, "값 없음", rec, NREC, 0);
	memcpy(absent, m, fdt_totalsize(m));

	puts("  복구 모드(2): 값이 0이고 wifi가 크기만 있는 자리를 가리켜도 값이 없을 때와 같다");
	l.no_emi = 0, l.no_gpueb = 0, l.no_wifi_region = 0;
	l.zero_emi = 1, l.zero_gpueb = 1, l.wifi_on_size_only = 1;
	reset();
	make_builtin(&b);
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m != NULL, "합치지 못했다");
	if (!m)
		return;
	check_recovery(m, "값 0", rec, NREC, 0);
	CHECK(same_tree(absent, m), "값이 0일 때와 없을 때가 다르다");

	puts("  기기 값이 없는 내장 트리도 복구 모드에서 같은 결과");
	reset();
	make_builtin(&(struct builtin_opts){ .device_values = 0 });
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m != NULL && same_tree(absent, m), "기기 값 없는 내장 트리에서 다르게 합쳤다");
}

static void test_charging_mode(void)
{
	struct builtin_opts b = { .device_values = 1 };
	struct lk_opts l = { .carves = chg, .n = NCHG, .mem_size = 0x300000000ULL, .gpueb_addr = 0x2a0000000ULL,
			     .gpueb_size = 0x200000, .no_emi = 1, .no_wifi_region = 1 };
	void *m;

	for (u32 mode = 8; mode <= 9; mode++) {
		printf("  꺼진 채 충전(%u): connsys만 끄고 GPUEB 값은 LK 것\n", mode);
		l.bootmode = mode;
		reset();
		make_builtin(&b);
		make_lk(&l);
		m = tb375fc_merge_lk(builtin, lk);
		CHECK(m != NULL, "%u: 합치지 못했다", mode);
		if (!m)
			continue;
		CHECK(get64(m, "/memory@40000000", "reg", 1) == 0x300000000ULL, "%u: 메모리 크기", mode);
		CHECK(carveouts_are(m, chg, NCHG), "%u: 예약 영역이 LK의 것이 아니다", mode);
		CHECK(get64(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_addr", 0) == 0x2a0000000ULL &&
		      get64(m, "/soc/gpueb@13c2fd1c", "gpueb_mem_size", 0) == 0x200000, "%u: GPUEB 메모리", mode);
		CHECK(!strcmp(status_of(m, "/soc/gpueb@13c2fd1c"), "okay") && !strcmp(status_of(m, "/soc/gpu@13000000"), "okay"),
		      "%u: GPUEB 쪽을 껐다", mode);
		CHECK(!strcmp(status_of(m, "/soc/consys@18001000"), "disabled") &&
		      !strcmp(status_of(m, "/soc/wifi@18000000"), "disabled") &&
		      !strcmp(status_of(m, "/soc/bluetooth@18800000"), "disabled"), "%u: connsys 쪽이 켜져 있다", mode);
		CHECK(get64(m, "/soc/consys@18001000", "emi-addr", 0) == 0 && !has_prop(m, "/soc/wifi@18000000", "memory-region"),
		      "%u: connsys 값이 남았다", mode);
		CHECK(dangling(m) == 0, "%u: 가리킬 곳 없는 phandle", mode);
		CHECK(shim_infos == 1 && shim_warns == 0, "%u: 알림 %d, 경고 %d", mode, shim_infos, shim_warns);
	}
}

static void test_partial_mode_filled(void)
{
	struct builtin_opts b = { .device_values = 1 };
	struct lk_opts l = { .carves = ref, .n = NREF, .bootmode = 2 };
	void *m;

	puts("  보통이 아닌 모드라도 LK가 다 채웠으면 보통처럼 합친다(기준 기기면 내장 트리와 같다)");
	reset();
	make_builtin(&b);
	make_lk(&l);
	m = tb375fc_merge_lk(builtin, lk);
	CHECK(m != NULL && same_tree(builtin, m), "다 채운 복구 모드 트리");
	CHECK(shim_infos == 1 && shim_warns == 0, "알림 %d, 경고 %d", shim_infos, shim_warns);
}

static void expect_fail(const char *what, const struct builtin_opts *b, const struct lk_opts *l, const void *lk_tree)
{
	void *m;

	reset();
	make_builtin(b);
	make_lk(l);
	m = tb375fc_merge_lk(builtin, lk_tree);
	CHECK(m == NULL, "%s: 합쳤다", what);
	CHECK(shim_warns == 1 && shim_infos == 0, "%s: 경고 %d, 알림 %d", what, shim_warns, shim_infos);
	CHECK(!memcmp(builtin, builtin_before, sizeof(builtin)), "%s: 내장 트리를 고쳤다", what);
}

static void test_failures(void)
{
	struct builtin_opts b = { .device_values = 1 };
	struct builtin_opts no_consys = { .device_values = 1, .no_consys = 1 };
	struct builtin_opts no_reserved = { .device_values = 0, .no_reserved = 1 };
	struct lk_opts ok = { .carves = ref, .n = NREF };
	struct lk_opts l;

	puts("  실패: 하나라도 빠지거나 맞지 않으면 내장 트리 그대로(NULL과 경고 하나)");
	expect_fail("LK 트리 없음", &b, &ok, NULL);
	l = ok, l.no_emi = 1;
	expect_fail("connsys emi-addr 없음", &b, &l, lk);
	l = ok, l.short_gpueb = 1;
	expect_fail("4바이트 gpueb_mem_size", &b, &l, lk);
	l = ok, l.mem_reg_len = 24;
	expect_fail("16의 배수가 아닌 메모리 reg", &b, &l, lk);
	l = ok, l.no_memory = 1;
	expect_fail("메모리 노드 없음", &b, &l, lk);
	l = ok, l.size_cells = 1;
	expect_fail("#size-cells 1", &b, &l, lk);
	l = ok, l.no_wifi_region = 1;
	expect_fail("wifi memory-region 없음", &b, &l, lk);
	l = ok, l.wifi_without_phandle = 1;
	expect_fail("wifi가 가리키는 예약 영역 없음", &b, &l, lk);
	l = ok, l.extra_carves = TB375FC_MAX_CARVEOUTS - NREF + 1;
	expect_fail("예약 영역이 너무 많다", &b, &l, lk);
	l = ok, l.twin = 1;
	expect_fail("바뀐 이름이 겹친다", &b, &l, lk);
	l = ok, l.devinfo_len = TB375FC_FDT_SIZE - 0x100;
	expect_fail("퓨즈 사본이 버퍼에 안 들어간다", &b, &l, lk);
	expect_fail("내장 트리에 connsys 없음", &no_consys, &ok, lk);
	expect_fail("내장 트리에 /reserved-memory 없음", &no_reserved, &ok, lk);

	/* 바뀐 곳(2026-12-11): 부팅 모드에 따른 실패 */
	puts("  실패: 보통 부팅이나 모르는 모드에서 비거나 0인 묶음, 어느 모드든 반만 찬 묶음과 틀린 길이");
	l = ok, l.zero_emi = 1;
	expect_fail("보통 부팅에 emi-addr 0", &b, &l, lk);
	l = ok, l.emi_cell0 = 1, l.no_wifi_region = 1;
	expect_fail("보통 부팅에 emi-addr 4바이트 0", &b, &l, lk);
	l = ok, l.no_gpueb = 1;
	expect_fail("보통 부팅에 GPUEB 없음", &b, &l, lk);
	l = ok, l.zero_gpueb = 1;
	expect_fail("보통 부팅에 GPUEB 0", &b, &l, lk);
	l = (struct lk_opts){ .carves = rec, .n = NREC, .no_atag_boot = 1, .no_emi = 1, .no_gpueb = 1, .no_wifi_region = 1 };
	expect_fail("모르는 모드에 복구 모양 트리", &b, &l, lk);
	l.no_atag_boot = 0, l.short_atag_boot = 1, l.bootmode = 2;
	expect_fail("8바이트 atag,boot에 복구 모양 트리", &b, &l, lk);
	l = ok, l.bootmode = 2, l.short_emi = 1;
	expect_fail("복구 모드에 4바이트 emi-addr", &b, &l, lk);
	l = ok, l.bootmode = 2, l.half_gpueb = 1;
	expect_fail("복구 모드에 gpueb_mem_addr만", &b, &l, lk);
	l = ok, l.bootmode = 2, l.no_gpueb = 1, l.no_wifi_region = 1;
	expect_fail("복구 모드에 emi-addr만 있고 wifi memory-region 없음", &b, &l, lk);
	l = ok, l.bootmode = 2, l.short_gpueb = 1;
	expect_fail("복구 모드에 4바이트 gpueb_mem_size", &b, &l, lk);
	l = (struct lk_opts){ .carves = rec, .n = 0, .bootmode = 2, .no_emi = 1, .no_gpueb = 1, .no_wifi_region = 1 };
	expect_fail("복구 모드에 예약 영역이 하나도 없다", &b, &l, lk);
	reset();
	make_builtin(&b);
	make_lk(&ok);
	((fdt32_t *)lk)[0] = cpu_to_fdt32(0xdeadbeef);
	CHECK(tb375fc_merge_lk(builtin, lk) == NULL && shim_warns == 1, "깨진 LK 머리를 받았다");

	puts("  실패 뒤에도 다시 합칠 수 있다(정적 버퍼와 표를 새로 쓴다)");
	reset();
	make_builtin(&b);
	make_lk(&ok);
	CHECK(tb375fc_merge_lk(builtin, lk) != NULL && same_tree(builtin, tb375fc_fdt), "실패 뒤 합치기");
}

static void test_names(void)
{
	char out[96];

	puts("  이름: gen_dts.py처럼 밑줄은 -, 소문자, @주소");
	CHECK(tb375fc_carveout_name(out, sizeof(out), "mblock-38-Shared_DMA", 0x8d900000) == 0 &&
	      !strcmp(out, "mblock-38-shared-dma@8d900000"), "'%s'", out);
	CHECK(tb375fc_carveout_name(out, sizeof(out), "mblock-1-x", 0x2c0000000ULL) == 0 && !strcmp(out, "mblock-1-x@2c0000000"),
	      "'%s'", out);
	CHECK(tb375fc_carveout_name(out, 12, "mblock-38-shared", 0x8d900000) == -FDT_ERR_NOSPACE, "긴 이름을 자르지 않고 막는다");
	CHECK(tb375fc_carveout_name(out, sizeof(out), NULL, 0) < 0, "이름 없음");
}

/* 파일 하나를 8바이트 정렬된 버퍼로 읽는다 */
static void *load(const char *path)
{
	FILE *f = fopen(path, "rb");
	void *buf;
	long n;

	if (!f || fseek(f, 0, SEEK_END) || (n = ftell(f)) <= 0 || fseek(f, 0, SEEK_SET)) {
		printf("  읽지 못했다: %s\n", path);
		exit(2);
	}
	buf = aligned_alloc(8, (n + 7) & ~7L);
	if (!buf || fread(buf, 1, n, f) != (size_t)n) {
		printf("  읽지 못했다: %s\n", path);
		exit(2);
	}
	fclose(f);
	if (fdt_check_header(buf) || fdt_totalsize(buf) > (u32)n) {
		printf("  FDT가 아니다: %s\n", path);
		exit(2);
	}
	return buf;
}

/*
 * 굽기 전 확인: 실제 내장 트리(build-test.sh의 test.dtb)와 기기에서 읽은 LK 트리(/sys/firmware/buntos/lk_fdt)를 합쳐
 * 내장 트리와 맞댄다. 기준 기기에서는 다른 줄이 없어야 한다. 퓨즈 사본은 값을 보이지 않고 같은지만 말한다.
 * 0 같다, 1 합치지 못했다, 3 다르다
 */
static int check_files(const char *builtin_path, const char *lk_path)
{
	void *b = load(builtin_path), *l = load(lk_path);
	const void *db, *dm;
	int lb, lm, diff;
	void *m;

	printf("  내장 트리 %u바이트, LK 트리 %u바이트, 합칠 버퍼 %d바이트\n", fdt_totalsize(b), fdt_totalsize(l), TB375FC_FDT_SIZE);
	/* 바뀐 곳(2026-12-11): 보통 부팅(0)이 아니면 꺼지는 노드와 빠진 예약 영역만큼 다르게 나오는 것이 맞다 */
	if (tb375fc_lk_bootmode_of(l) == U32_MAX)
		puts("  LK 부팅 모드: 모름(보통 부팅처럼 모든 값이 있어야 합친다)");
	else
		printf("  LK 부팅 모드: %u%s\n", tb375fc_lk_bootmode_of(l),
		       tb375fc_lk_bootmode_of(l) ? " (보통이 아니다: LK가 비운 묶음은 꺼지고 그만큼 다른 줄이 나온다)" : " (보통)");
	m = tb375fc_merge_lk(b, l);
	if (!m) {
		puts("  합치지 못했다(까닭은 위 경고)");
		free(b);
		free(l);
		return 1;
	}
	printf("  합친 트리 %u바이트\n", fdt_totalsize(m));
	db = fdt_getprop(b, fdt_path_offset(b, "/chosen"), "atag,devinfo", &lb);
	dm = fdt_getprop(m, fdt_path_offset(m, "/chosen"), "atag,devinfo", &lm);
	printf("  퓨즈 사본: %s\n", !db ? "내장 트리에 없다" : db && dm && lb == lm && !memcmp(db, dm, lb) ? "같다" : "다르다");
	diff = tree_diff(b, m, 200);
	printf("  내장 트리와 다른 줄 %d개\n", diff);
	free(b);
	free(l);
	return diff ? 3 : 0;
}

int main(int argc, char **argv)
{
	/* 줄마다 내보낸다: 산니타이저가 멈춰도 앞선 줄은 남는다 */
	setvbuf(stdout, NULL, _IOLBF, 0);
	if (argc == 3)
		return check_files(argv[1], argv[2]);
	test_names();
	test_reference_device();
	test_other_device();
	test_generic_builtin();
	test_failures();
	/* 바뀐 곳(2026-12-11): 부팅 모드 */
	test_bootmode_of();
	test_recovery_mode();
	test_charging_mode();
	test_partial_mode_filled();
	if (failures) {
		printf("  실패 %d개\n", failures);
		return 1;
	}
	puts("  모두 통과");
	return 0;
}
