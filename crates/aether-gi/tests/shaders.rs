use aether_gi::{CLIPMAP_WGSL, WORLD_GATHER_WGSL};

fn assert_layout(module: &naga::Module, name: &str, size: u32, offsets: &[u32]) {
    let ty = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some(name))
        .unwrap()
        .1;
    let naga::TypeInner::Struct { members, span } = &ty.inner else {
        panic!("{name} should be a struct");
    };
    assert_eq!(*span, size, "{name}");
    assert_eq!(
        members
            .iter()
            .map(|member| member.offset)
            .collect::<Vec<_>>(),
        offsets,
        "{name}"
    );
}

#[test]
fn wgsl_passes_parse_and_validate_without_optional_gpu_capabilities() {
    for (entry, source) in [
        ("trace_clipmap", CLIPMAP_WGSL),
        ("gather_world", WORLD_GATHER_WGSL),
    ] {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{entry}: {}", error.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{entry}: {}", error.emit_to_string(source)));
        assert_eq!(module.entry_points.len(), 1);
        assert_eq!(module.entry_points[0].name, entry);
        assert_eq!(module.entry_points[0].stage, naga::ShaderStage::Compute);
        assert_eq!(module.entry_points[0].workgroup_size, [64, 1, 1]);
        if entry == "trace_clipmap" {
            assert_layout(&module, "Settings", 16, &[0, 4, 8, 12]);
            assert_layout(&module, "Level", 32, &[0, 12, 16, 20, 24]);
            assert_layout(&module, "RayInput", 32, &[0, 16]);
            assert_layout(&module, "TraceResult", 48, &[0, 16, 32]);
        } else {
            assert_eq!(aether_gi::OCT_EDGE, 8);
            assert_layout(&module, "Grid", 32, &[0, 16, 28]);
            assert_layout(&module, "Probe", 160, &[0, 144]);
            assert_layout(&module, "Texel", 32, &[0, 16, 24]);
            assert_layout(&module, "Query", 32, &[0, 16]);
        }
    }
}
