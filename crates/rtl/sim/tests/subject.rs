use rtl_common::stat::with_stats;
use rtl_sim::{subject_designs, subject_dpi_sources};

fn normalize(text: &str) -> String {
    let mut uncommented = String::new();
    for line in text.lines() {
        uncommented.push_str(line.split("//").next().unwrap());
        uncommented.push(' ');
    }
    uncommented.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn module_header<'a>(rtl: &'a str, module: &str) -> &'a str {
    let marker = format!("module {module}(");
    let start = rtl
        .find(&marker)
        .unwrap_or_else(|| panic!("missing module {module}"));
    let rest = &rtl[start..];
    let end = rest
        .find("\n);")
        .unwrap_or_else(|| panic!("unterminated module {module}"));
    &rest[..end]
}

#[test]
fn subject_designs_lower_four_boundary_modules_at_subject_widths() {
    let (designs, table) = with_stats(|| subject_designs(50_000_000));
    let names: Vec<_> = designs.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        ["IbusDpiDevice", "BusDpiDevice", "BenchTimer", "Clint"]
    );
    assert_eq!(table.counters().len(), 37);
    assert!(
        table
            .counters()
            .iter()
            .all(|counter| counter.source == "bench_timer")
    );
    assert!(
        table
            .counters()
            .iter()
            .any(|counter| counter.name == "stat_bench_timer_steps")
    );

    for (name, design) in &designs {
        assert!(design.verify(), "{name} failed verification");
        let dir = nzea_test::lower(design, name);
        let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
        let header = normalize(module_header(&rtl, name));
        let writable = *name != "IbusDpiDevice";
        for required in [
            "input clock",
            "resetN",
            "bus_req_ready",
            "bus_req_valid",
            "input [31:0] bus_req_bits_addr",
            if writable {
                "input [3:0] bus_req_bits_wstrb, bus_req_bits_user"
            } else {
                "input [3:0] bus_req_bits_user"
            },
            "bus_req_bits_id",
            "bus_resp_ready",
            "bus_resp_valid",
            "output [31:0] bus_resp_bits_data",
            "output [3:0] bus_resp_bits_user",
            "bus_resp_bits_id",
        ] {
            assert!(
                header.contains(required),
                "{name} missing `{required}`:\n{header}"
            );
        }
        for required in [
            "bus_req_bits_wdata",
            "bus_req_bits_wen",
            "bus_req_bits_wstrb",
        ] {
            assert_eq!(
                header.contains(required),
                writable,
                "{name} `{required}`:\n{header}"
            );
        }
        assert_eq!(
            header.contains("[31:0] bus_req_bits_addr, bus_req_bits_wdata"),
            writable,
            "{name} wdata width:\n{header}"
        );
        assert_eq!(
            header.contains("boundary_timer_interrupt"),
            *name == "Clint"
        );
        assert_eq!(header.contains("timeResetN"), *name == "Clint");
        if *name == "BenchTimer" {
            assert!(rtl.contains("stat_bench_timer_steps"));
        }
    }
}

#[test]
fn subject_dpi_sources_cover_the_bus_wrappers() {
    let files = subject_dpi_sources();
    let names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "NzeaDpiIbusRead.sv",
            "NzeaDpiBusRead.sv",
            "NzeaDpiBusWrite.sv"
        ]
    );

    for (name, source) in &files {
        match *name {
            "NzeaDpiBusWrite.sv" => {
                assert!(source.contains("module NzeaDpiBusWrite("));
                assert!(source.contains("function void bus_write("));
                assert!(!source.contains("bus_read("));
            }
            "NzeaDpiIbusRead.sv" | "NzeaDpiBusRead.sv" => {
                let module = name.trim_end_matches(".sv");
                assert!(source.contains(&format!("module {module}(")));
                assert!(source.contains("function void bus_read("));
                assert!(!source.contains("ibus_read"));
                assert!(source.contains("[31:0] addr"));
                assert!(source.contains("input  int addr") || source.contains("input int addr"));
                assert!(source.contains("[31:0] rdata"));
                assert!(source.contains("output int rdata"));
            }
            other => panic!("unexpected wrapper {other}"),
        }
    }

    let designs = subject_designs(50_000_000);
    let ibus = designs
        .iter()
        .find(|(name, _)| *name == "IbusDpiDevice")
        .unwrap();
    let ibus_dir = nzea_test::lower(&ibus.1, "IbusDpiDevice");
    let ibus_rtl = std::fs::read_to_string(ibus_dir.path().join("design.sv")).unwrap();
    assert!(ibus_rtl.contains("NzeaDpiIbusRead"));
    assert!(!ibus_rtl.contains("NzeaDpiBusRead"));
    assert!(!ibus_rtl.contains("NzeaDpiBusWrite"));

    let dbus = designs
        .iter()
        .find(|(name, _)| *name == "BusDpiDevice")
        .unwrap();
    let dbus_dir = nzea_test::lower(&dbus.1, "BusDpiDevice");
    let dbus_rtl = std::fs::read_to_string(dbus_dir.path().join("design.sv")).unwrap();
    assert!(dbus_rtl.contains("NzeaDpiBusRead"));
    assert!(dbus_rtl.contains("NzeaDpiBusWrite"));
    assert!(!dbus_rtl.contains("NzeaDpiIbusRead"));
}
