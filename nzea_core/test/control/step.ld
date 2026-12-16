ENTRY(_start)
SECTIONS {
  . = 0x80000000;
  .text : { *(.text.start) *(.text*) }
  .rodata : { *(.rodata* .srodata*) }
  .data : { *(.data* .sdata*) }
  .bss : { *(.bss* .sbss*) }
  ASSERT(. < 0x8000c000, "image overlaps output port")
}
