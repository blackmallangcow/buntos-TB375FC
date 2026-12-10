#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# 작업 트리의 setup.c를 고쳐 커널에 넣은 트리를 쓰게 한다(시험용). build.sh prepare가 되돌린다.
#
# LK의 트리를 버리기 전에 LK가 이번 부팅을 왜 시작했는지 읽어 명령줄에 붙인다(2026-12-04).
# /chosen의 atag,boot는 MediaTek 부팅 모드다(0 보통, 8 꺼진 채 충전: 충전기가 꺼진 기기를 켰다).
# initrd 뒤 bootconfig의 androidboot.bootreason은 켠 까닭이다(usb, reboot 들).
# 꺼진 채 충전 부팅에서는 LK가 Wi-Fi·블루투스 펌웨어를 올리지 않으므로 사용자 공간이 데스크톱 대신
# 충전 화면으로 간다(buntos-charging-generator, docs/tb375fc/offmode-charging.md).
#
# LK의 트리를 통째로 남겨 /sys/firmware/buntos/lk_fdt(root만 읽기)로 내놓는다(2026-12-09, 설치기·복구 설계안 3.1절).
# 내장 트리로 바꾸면 그 자리를 아무도 잡아 두지 않으므로 memblock으로 잡고, 늦은 initcall에서 CRC를 다시 맞대어
# 덮어쓰였으면 내놓지 않는다. 기기에서 gen_dts.py를 이 파일에 돌려 시험 dts와 같은지 본 뒤에 LK 값 합치기를 켠다.
# 트리에는 기기 식별자(퓨즈 사본 등)가 있어 0400이다.
#
# 바뀐 곳(2026-12-10): 기기에서 맞대 보니 같았으므로 LK 값 합치기를 켰다(설계안 3.1절 (2)). 내장 트리를 쓰기 가능한 사본에
# 옮기고 LK 트리의 메모리, 예약 영역(mblock-*), connsys·GPUEB 펌웨어 자리, 퓨즈 사본을 넣어 그 사본으로 켠다(tb375fc_merge_lk).
# 값을 모두 먼저 맞춰 보고, 하나라도 맞지 않으면 내장 트리 그대로 켠다. 시험: tests/lk-merge-test.c, 굽기 전 확인 tests/merge-check.sh
import os
import sys
t = sys.argv[1]; dtb = sys.argv[2]
p = t + '/arch/arm64/kernel/setup.c'
s = open(p).read()
inc = '#include <linux/of_fdt.h>\n'
old1 = '''static void __init setup_machine_fdt(phys_addr_t dt_phys)
{
	int size = 0;
	void *dt_virt = fixmap_remap_fdt(dt_phys, &size, PAGE_KERNEL);
	const char *name;

	if (dt_virt)
		memblock_reserve(dt_phys, size);

'''
new1 = '''extern const char __tb375fc_dtb[];

/*
 * The bootloader says why it started in its own tree: atag,boot in /chosen holds the
 * MediaTek boot mode (0 normal, 8 power-off charging: a charger powered the tablet on)
 * and the bootconfig after its initrd holds androidboot.bootreason. The built-in tree
 * drops both, so hand them to user space as buntos.lk_bootmode= and buntos.lk_bootreason=.
 * In power-off charging LK does not load the Wi-Fi and Bluetooth firmware.
 */
static u32 tb375fc_lk_bootmode = U32_MAX;
static char tb375fc_lk_bootreason[24];

/*
 * The bootloader's own tree, kept as it was handed over. Once the built-in tree is used
 * nothing reserves it, so it is reserved here and shown read-only, root only, as
 * /sys/firmware/buntos/lk_fdt (it carries device identifiers). User space compares what
 * LK fills in (memory, reserved regions, firmware addresses, the fuse copy) with the
 * built-in tree before the kernel merges them.
 */
static phys_addr_t tb375fc_lk_fdt_phys __initdata;
static int tb375fc_lk_fdt_size __initdata;
static u32 tb375fc_lk_fdt_crc __initdata;
static const void *tb375fc_lk_fdt_virt __initdata;

static u64 __init tb375fc_lk_cells(const fdt32_t *p, int len)
{
	if (len == 8)
		return ((u64)fdt32_to_cpu(p[0]) << 32) | fdt32_to_cpu(p[1]);
	return len == 4 ? fdt32_to_cpu(p[0]) : 0;
}

static void __init tb375fc_lk_bootreason_from(const char *s, const char *e)
{
	const char *k = strnstr(s, "androidboot.bootreason", e - s);
	size_t i = 0;

	if (!k)
		return;
	k += strlen("androidboot.bootreason");
	while (k < e && (*k == ' ' || *k == '=' || *k == '"'))
		k++;
	while (k < e && i < sizeof(tb375fc_lk_bootreason) - 1 &&
	       (isalnum(*k) || *k == '_' || *k == '-' || *k == ','))
		tb375fc_lk_bootreason[i++] = *k++;
	tb375fc_lk_bootreason[i] = '\\0';
}

static void __init tb375fc_lk_boot_info(phys_addr_t lk)
{
	u64 start = 0, end = 0, n;
	int size = 0, off, len;
	const fdt32_t *p;
	void *fdt;
	u8 *t;

	if (!lk || !IS_ALIGNED(lk, 8))
		return;
	fdt = fixmap_remap_fdt(lk, &size, PAGE_KERNEL);
	if (!fdt)
		return;
	/* tb375fc_merge_lk() reads it next, while the fixmap still maps it */
	tb375fc_lk_fdt_virt = fdt;
	/* Keep the whole tree for tb375fc_lk_fdt_init(); the CRC tells if it was overwritten */
	if (!memblock_reserve(lk, size)) {
		tb375fc_lk_fdt_phys = lk;
		tb375fc_lk_fdt_size = size;
		tb375fc_lk_fdt_crc = crc32_be(~0, fdt, size);
	}
	off = fdt_path_offset(fdt, "/chosen");
	if (off < 0)
		return;
	p = fdt_getprop(fdt, off, "atag,boot", &len);
	if (p && len >= 12)
		tb375fc_lk_bootmode = get_unaligned_le32((const u8 *)p + 8);
	p = fdt_getprop(fdt, off, "linux,initrd-start", &len);
	if (p)
		start = tb375fc_lk_cells(p, len);
	p = fdt_getprop(fdt, off, "linux,initrd-end", &len);
	if (p)
		end = tb375fc_lk_cells(p, len);
	if (!start || end <= start)
		return;
	n = min_t(u64, end - start, SZ_64K);
	t = early_memremap(end - n, n);
	if (!t)
		return;
	if (n > 20 && !memcmp(t + n - 12, "#BOOTCONFIG\\n", 12)) {
		u32 bsize = get_unaligned_le32(t + n - 20);

		if (bsize <= n - 20)
			tb375fc_lk_bootreason_from((const char *)t + n - 20 - bsize,
						   (const char *)t + n - 20);
	}
	early_memunmap(t, n);
}

static void __init tb375fc_lk_cmdline(void)
{
	char arg[64];

	if (tb375fc_lk_bootmode == U32_MAX)
		return;
	snprintf(arg, sizeof(arg), " buntos.lk_bootmode=%u", tb375fc_lk_bootmode);
	strlcat(boot_command_line, arg, COMMAND_LINE_SIZE);
	if (!tb375fc_lk_bootreason[0])
		return;
	snprintf(arg, sizeof(arg), " buntos.lk_bootreason=%s", tb375fc_lk_bootreason);
	strlcat(boot_command_line, arg, COMMAND_LINE_SIZE);
}

static int __init tb375fc_lk_fdt_init(void)
{
	static __ro_after_init BIN_ATTR_SIMPLE_ADMIN_RO(lk_fdt);
	struct kobject *dir;
	void *fdt;
	int ret;

	if (!tb375fc_lk_fdt_size)
		return 0;
	fdt = memremap(tb375fc_lk_fdt_phys, tb375fc_lk_fdt_size, MEMREMAP_WB);
	if (!fdt)
		return -ENOMEM;
	/* Show nothing rather than a tree that something wrote over */
	if (crc32_be(~0, fdt, tb375fc_lk_fdt_size) != tb375fc_lk_fdt_crc) {
		pr_warn("buntos: the bootloader's tree changed after boot, not creating lk_fdt\\n");
		memunmap(fdt);
		return 0;
	}
	dir = kobject_create_and_add("buntos", firmware_kobj);
	if (!dir) {
		memunmap(fdt);
		return -ENOMEM;
	}
	bin_attr_lk_fdt.private = fdt;
	bin_attr_lk_fdt.size = tb375fc_lk_fdt_size;
	ret = sysfs_create_bin_file(dir, &bin_attr_lk_fdt);
	if (ret) {
		kobject_put(dir);
		memunmap(fdt);
	}
	return ret;
}
late_initcall(tb375fc_lk_fdt_init);

/*
 * The values LK fills in for this device (installer and recovery design 3.1 (2)). The built-in
 * tree carries what LK wrote on the reference tablet (gen_dts.py). A writable copy of it takes
 * this device's values from the bootloader's tree instead, so that one boot image fits other
 * units: memory, LK's carve-outs in /reserved-memory (but its framebuffer and pstore, which the
 * board tree has), the connsys and GPUEB firmware addresses and the fuse copy. All or nothing:
 * every value is read and checked before the copy changes, and when one is missing or does not
 * fit the built-in tree is used as it is, as before. The copy is not __initdata because
 * /sys/firmware/fdt reads it after boot. Its size is the built-in tree's plus 64 KiB.
 */
#define TB375FC_FDT_SIZE @FDT_SIZE@
#define TB375FC_MAX_CARVEOUTS 96

static u8 tb375fc_fdt[TB375FC_FDT_SIZE] __aligned(8);

struct tb375fc_carveout {
	int node;	/* in the bootloader's tree */
	u64 addr;
	bool wifi;	/* the one /wifi@18000000 memory-region points at */
};
static struct tb375fc_carveout tb375fc_carveouts[TB375FC_MAX_CARVEOUTS] __initdata;

/* A property whose length is between min and max bytes, else NULL */
static const void *__init tb375fc_prop(const void *fdt, int node, const char *name, int min, int max,
				       int *lenp)
{
	const void *v;
	int len;

	if (node < 0)
		return NULL;
	v = fdt_getprop(fdt, node, name, &len);
	if (!v || len < min || len > max)
		return NULL;
	if (lenp)
		*lenp = len;
	return v;
}

static bool __init tb375fc_cells_2_2(const void *fdt, int node)
{
	const fdt32_t *a = tb375fc_prop(fdt, node, "#address-cells", 4, 4, NULL);
	const fdt32_t *s = tb375fc_prop(fdt, node, "#size-cells", 4, 4, NULL);

	return a && s && fdt32_to_cpu(*a) == 2 && fdt32_to_cpu(*s) == 2;
}

/* Like gen_dts.py: '_' becomes '-', lower case, and the address as the unit address */
static int __init tb375fc_carveout_name(char *out, int size, const char *lk_name, u64 addr)
{
	int n, i;

	if (!lk_name)
		return -FDT_ERR_BADSTRUCTURE;
	n = snprintf(out, size, "%s@%llx", lk_name, (unsigned long long)addr);
	if (n < 0 || n >= size)
		return -FDT_ERR_NOSPACE;
	for (i = 0; lk_name[i]; i++)
		out[i] = out[i] == '_' ? '-' : tolower(out[i]);
	return 0;
}

#define TB375FC_FAIL(_what, _err)	\\
	do {				\\
		what = (_what);		\\
		err = (_err);		\\
		goto fail;		\\
	} while (0)

static void *__init tb375fc_merge_lk(const void *builtin, const void *lk)
{
	const void *mem, *emi, *gpueb_addr, *gpueb_size, *devinfo;
	int mem_len, devinfo_len, n = 0, i, j, node, res, err = 0;
	struct tb375fc_carveout c;
	const fdt32_t *ph;
	const char *what;
	u32 wifi_lk, wifi_ph;
	char name[96];
	void *dst = tb375fc_fdt;

	if (!lk) {
		pr_warn("buntos: no tree from the bootloader, the built-in tree is used as it is\\n");
		return NULL;
	}
	if (fdt_check_header(lk) || fdt_check_header(builtin))
		TB375FC_FAIL("tree header", -FDT_ERR_BADSTRUCTURE);
	if (!tb375fc_cells_2_2(lk, 0) || !tb375fc_cells_2_2(builtin, 0))
		TB375FC_FAIL("root #address-cells, #size-cells", -FDT_ERR_BADNCELLS);

	/* Read and check every value first */
	node = fdt_node_offset_by_prop_value(lk, -1, "device_type", "memory", sizeof("memory"));
	mem = tb375fc_prop(lk, node, "reg", 16, 16 * 16, &mem_len);
	if (!mem || mem_len % 16)
		TB375FC_FAIL("memory reg", -FDT_ERR_BADVALUE);
	node = fdt_path_offset(lk, "/consys@18000000");
	emi = tb375fc_prop(lk, node, "emi-addr", 8, 8, NULL);
	if (!emi)
		TB375FC_FAIL("connsys emi-addr", -FDT_ERR_NOTFOUND);
	node = fdt_path_offset(lk, "/soc/gpueb@13c00000");
	gpueb_addr = tb375fc_prop(lk, node, "gpueb_mem_addr", 8, 8, NULL);
	gpueb_size = tb375fc_prop(lk, node, "gpueb_mem_size", 8, 8, NULL);
	if (!gpueb_addr || !gpueb_size)
		TB375FC_FAIL("GPUEB memory", -FDT_ERR_NOTFOUND);
	node = fdt_path_offset(lk, "/chosen");
	devinfo = tb375fc_prop(lk, node, "atag,devinfo", 1, TB375FC_FDT_SIZE, &devinfo_len);
	if (!devinfo)
		TB375FC_FAIL("fuse copy", -FDT_ERR_NOTFOUND);
	node = fdt_path_offset(lk, "/wifi@18000000");
	ph = tb375fc_prop(lk, node, "memory-region", 4, 4, NULL);
	wifi_lk = ph ? fdt32_to_cpu(*ph) : 0;
	if (!wifi_lk || wifi_lk == (u32)-1)
		TB375FC_FAIL("wifi memory-region", -FDT_ERR_BADPHANDLE);

	res = fdt_path_offset(lk, "/reserved-memory");
	if (!tb375fc_cells_2_2(lk, res))
		TB375FC_FAIL("/reserved-memory", res < 0 ? res : -FDT_ERR_BADNCELLS);
	fdt_for_each_subnode(node, lk, res) {
		const char *nm = fdt_get_name(lk, node, NULL);
		const void *reg = tb375fc_prop(lk, node, "reg", 16, 16, NULL);

		/* gen_dts.py takes the same nodes: one 16-byte reg, not the board tree's two */
		if (!nm || !reg || !strcmp(nm, "mblock-14-framebuffer") || !strcmp(nm, "mblock-2-pstore"))
			continue;
		if (n == TB375FC_MAX_CARVEOUTS)
			TB375FC_FAIL("carve-outs (too many)", -FDT_ERR_NOSPACE);
		c.node = node;
		c.addr = get_unaligned_be64(reg);
		c.wifi = fdt_get_phandle(lk, node) == wifi_lk;
		/* Highest address first: each new node goes first, so the copy lists them lowest first */
		for (j = n++; j > 0 && tb375fc_carveouts[j - 1].addr < c.addr; j--)
			tb375fc_carveouts[j] = tb375fc_carveouts[j - 1];
		tb375fc_carveouts[j] = c;
	}
	if (node != -FDT_ERR_NOTFOUND)
		TB375FC_FAIL("/reserved-memory", node);
	for (i = j = 0; i < n; i++)
		j += tb375fc_carveouts[i].wifi;
	if (!n || j != 1)
		TB375FC_FAIL("wifi carve-out", -FDT_ERR_NOTFOUND);

	/* Then change the copy */
	err = fdt_open_into(builtin, dst, TB375FC_FDT_SIZE);
	if (err)
		TB375FC_FAIL("copy of the built-in tree", err);
	node = fdt_node_offset_by_prop_value(dst, -1, "device_type", "memory", sizeof("memory"));
	err = node < 0 ? node : fdt_setprop(dst, node, "reg", mem, mem_len);
	if (err)
		TB375FC_FAIL("memory reg", err);
	node = fdt_node_offset_by_compatible(dst, -1, "mediatek,mt6897-consys");
	err = node < 0 ? node : fdt_setprop(dst, node, "emi-addr", emi, 8);
	if (err)
		TB375FC_FAIL("connsys emi-addr", err);
	node = fdt_node_offset_by_compatible(dst, -1, "mediatek,mt6897-gpufreq");
	err = node < 0 ? node : fdt_setprop(dst, node, "gpueb_mem_addr", gpueb_addr, 8);
	if (!err)
		err = fdt_setprop(dst, node, "gpueb_mem_size", gpueb_size, 8);
	if (err)
		TB375FC_FAIL("GPUEB memory", err);
	node = fdt_path_offset(dst, "/chosen");
	err = node < 0 ? node : fdt_setprop(dst, node, "atag,devinfo", devinfo, devinfo_len);
	if (err)
		TB375FC_FAIL("fuse copy", err);

	/* The wifi carve-out keeps the built-in tree's phandle; a tree without one gets a new one */
	node = fdt_node_offset_by_compatible(dst, -1, "mediatek,mt6897-wifi");
	if (node < 0)
		TB375FC_FAIL("wifi node", node);
	ph = tb375fc_prop(dst, node, "memory-region", 4, 4, NULL);
	wifi_ph = ph ? fdt32_to_cpu(*ph) : 0;
	err = wifi_ph ? 0 : fdt_generate_phandle(dst, &wifi_ph);
	if (err)
		TB375FC_FAIL("wifi phandle", err);

	/* Drop the reference tablet's carve-outs (gen_dts.py names them mblock-*) */
	res = fdt_path_offset(dst, "/reserved-memory");
	if (!tb375fc_cells_2_2(dst, res))
		TB375FC_FAIL("built-in /reserved-memory", res < 0 ? res : -FDT_ERR_BADNCELLS);
	node = fdt_first_subnode(dst, res);
	while (node >= 0) {
		const char *nm = fdt_get_name(dst, node, NULL);

		if (nm && !strncmp(nm, "mblock-", 7)) {
			err = fdt_del_node(dst, node);
			if (err)
				TB375FC_FAIL("old carve-out", err);
			node = fdt_first_subnode(dst, res);
		} else {
			node = fdt_next_subnode(dst, node);
		}
	}
	if (node != -FDT_ERR_NOTFOUND)
		TB375FC_FAIL("built-in /reserved-memory", node);

	for (i = 0; i < n; i++) {
		const struct tb375fc_carveout *e = &tb375fc_carveouts[i];

		err = tb375fc_carveout_name(name, sizeof(name), fdt_get_name(lk, e->node, NULL), e->addr);
		if (err)
			TB375FC_FAIL("carve-out name", err);
		node = fdt_add_subnode(dst, res, name);
		if (node < 0)
			TB375FC_FAIL("carve-out", node);
		err = fdt_setprop(dst, node, "reg", fdt_getprop(lk, e->node, "reg", NULL), 16);
		if (!err && fdt_getprop(lk, e->node, "no-map", NULL))
			err = fdt_setprop_empty(dst, node, "no-map");
		if (!err && e->wifi)
			err = fdt_setprop_string(dst, node, "compatible", "shared-dma-pool");
		if (!err && e->wifi)
			err = fdt_setprop_u32(dst, node, "phandle", wifi_ph);
		if (err)
			TB375FC_FAIL("carve-out", err);
	}
	node = fdt_node_offset_by_compatible(dst, -1, "mediatek,mt6897-wifi");
	err = node < 0 ? node : fdt_setprop_u32(dst, node, "memory-region", wifi_ph);
	if (!err)
		err = fdt_pack(dst);
	if (err)
		TB375FC_FAIL("wifi memory-region", err);
	pr_info("buntos: the bootloader's memory, %d carve-outs, connsys, GPUEB and fuse values are in the tree\\n", n);
	return dst;

fail:
	pr_warn("buntos: the built-in tree is used as it is: the bootloader's %s did not fit (%d)\\n", what, err);
	return NULL;
}

static void __init setup_machine_fdt(phys_addr_t dt_phys)
{
	int size = 0;
	void *dt_virt = (void *)__tb375fc_dtb;
	const char *name;

	/* Read why the bootloader started before its tree is dropped */
	tb375fc_lk_boot_info(dt_phys);

	/* Test kernel: use the built-in tree, with this device's values from the bootloader's */
	if (tb375fc_merge_lk(__tb375fc_dtb, tb375fc_lk_fdt_virt)) {
		dt_virt = tb375fc_fdt;
		dt_phys = __pa_symbol(tb375fc_fdt);
	} else {
		dt_phys = __pa_symbol(__tb375fc_dtb);
	}

'''
old2 = '''	/* Early fixups are done, map the FDT as read-only now */
	fixmap_remap_fdt(dt_phys, &size, PAGE_KERNEL_RO);

'''
new2 = '''	/* The built-in bootargs are in boot_command_line now */
	tb375fc_lk_cmdline();

'''
# 바뀐 곳(2026-12-10): LK 값 합치기(설계안 3.1절 (2)). 합친 사본을 담을 버퍼는 내장 트리 크기에 64 KiB를 더해 잡는다.
# 넘치면 합치기가 실패하고 내장 트리 그대로 켠다(커널 기록에 까닭이 남는다)
fdt_size = (os.path.getsize(dtb) + 0x10000 + 0xfff) & ~0xfff
assert new1.count('@FDT_SIZE@') == 1
new1 = new1.replace('@FDT_SIZE@', hex(fdt_size))
assert s.count(old1) == 1 and s.count(old2) == 1 and s.count(inc) == 1
# 바뀐 곳(2026-12-09): LK 트리를 내놓는 데 crc32, kobject, sysfs를 더 쓴다
s = s.replace(inc, inc + '#include <linux/crc32.h>\n#include <linux/ctype.h>\n#include <linux/io.h>\n#include <linux/kobject.h>\n'
              '#include <linux/libfdt.h>\n#include <linux/sysfs.h>\n#include <linux/unaligned.h>\n')
s = s.replace(old1, new1).replace(old2, new2)
open(p, 'w').write(s)
# REUSE-IgnoreStart
open(t + '/arch/arm64/kernel/tb375fc-dtb.S', 'w').write(f'''/* SPDX-License-Identifier: GPL-2.0 */
	.section .rodata, "a"
	.balign 8
	.globl __tb375fc_dtb
__tb375fc_dtb:
	.incbin "{dtb}"
''')
# REUSE-IgnoreEnd
m = t + '/arch/arm64/kernel/Makefile'
ms = open(m).read()
if 'tb375fc-dtb.o' not in ms:
    ms += '\nobj-y += tb375fc-dtb.o\n'
    open(m, 'w').write(ms)
print('적용')
