extends SceneTree

var view: Camera3D
var target: Vector3

func _initialize() -> void:
	run.call_deferred()

func fail(message: String) -> void:
	push_error(message)
	quit(1)

func vector(values: Array) -> Vector3:
	return Vector3(values[0], values[1], values[2])

func file_json(path: String, value: Dictionary) -> void:
	var output := FileAccess.open(path, FileAccess.WRITE)
	output.store_string(JSON.stringify(value))

func rgba(path: String, image: Image) -> void:
	image.convert(Image.FORMAT_RGBA8)
	var output := FileAccess.open(path, FileAccess.WRITE)
	output.store_buffer(image.get_data())

func capture_stats(viewport: RID) -> Dictionary:
	return {
		"draw_calls": RenderingServer.viewport_get_render_info(viewport, RenderingServer.VIEWPORT_RENDER_INFO_TYPE_VISIBLE, RenderingServer.VIEWPORT_RENDER_INFO_DRAW_CALLS_IN_FRAME),
		"triangles": RenderingServer.viewport_get_render_info(viewport, RenderingServer.VIEWPORT_RENDER_INFO_TYPE_VISIBLE, RenderingServer.VIEWPORT_RENDER_INFO_PRIMITIVES_IN_FRAME),
	}

func draw(eye: Array) -> void:
	view.look_at_from_position(vector(eye), target)
	await RenderingServer.frame_post_draw

func run() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 1:
		fail("Expected a benchmark job file")
		return
	var job: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(args[0]))
	var importer := GLTFDocument.new()
	var state := GLTFState.new()
	var import_status := importer.append_from_file(job.fixture, state)
	if import_status != OK:
		fail("Could not load the shared glTF: " + error_string(import_status))
		return
	var scene := importer.generate_scene(state)
	if scene == null:
		fail("Could not instantiate the shared glTF")
		return
	root.add_child(scene)
	var meshes := scene.find_children("*", "MeshInstance3D", true, false)
	var lights := scene.find_children("*", "DirectionalLight3D", true, false)
	if meshes.size() != 101 or lights.size() != 1:
		fail("Unexpected fixture nodes")
		return

	var materials: Dictionary = {}
	for mesh: MeshInstance3D in meshes:
		for i in mesh.mesh.get_surface_count():
			var material := mesh.get_active_material(i) as StandardMaterial3D
			if material == null or not is_zero_approx(material.metallic):
				fail("Fixture requires dielectric StandardMaterial3D surfaces")
				return
			material.diffuse_mode = BaseMaterial3D.DIFFUSE_LAMBERT
			material.specular_mode = BaseMaterial3D.SPECULAR_DISABLED
			materials[material.resource_name] = {
				"albedo_srgb": [material.albedo_color.r, material.albedo_color.g, material.albedo_color.b],
				"roughness": material.roughness,
			}

	var light: DirectionalLight3D = lights[0]
	var imported_energy := light.light_energy
	light.light_energy = job.light_energy
	light.light_specular = 0.0
	light.shadow_enabled = false
	var info := {
		"engine": Engine.get_version_info(),
		"fixture_meshes": meshes.size(),
		"materials": materials,
		"direction_toward_light": [light.global_basis.z.x, light.global_basis.z.y, light.global_basis.z.z],
		"glTF_imported_light_energy": imported_energy,
		"configured_light_energy": light.light_energy,
	}
	if job.stage == "inspect":
		file_json(job.result, info)
		quit()
		return

	root.msaa_3d = Viewport.MSAA_DISABLED
	root.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
	root.use_taa = false
	root.scaling_3d_scale = 1.0
	var world := WorldEnvironment.new()
	var environment := Environment.new()
	environment.background_mode = Environment.BG_COLOR
	environment.background_color = Color.BLACK
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_DISABLED
	environment.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	world.environment = environment
	root.add_child(world)

	target = vector(job.camera.target)
	view = Camera3D.new()
	view.fov = job.camera.fov
	view.near = job.camera.near
	view.far = job.camera.far
	view.keep_aspect = Camera3D.KEEP_HEIGHT
	root.add_child(view)
	view.make_current()

	var viewport := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(viewport, true)
	info.merge({
		"rendering_method": RenderingServer.get_current_rendering_method(),
		"rendering_driver": RenderingServer.get_current_rendering_driver_name(),
		"adapter": RenderingServer.get_video_adapter_name(),
		"adapter_vendor": RenderingServer.get_video_adapter_vendor(),
		"adapter_api_version": RenderingServer.get_video_adapter_api_version(),
		"driver": OS.get_video_adapter_driver_info(),
	}, true)

	if job.stage == "quality":
		var views: Array[Dictionary] = []
		for sample: Dictionary in job.views:
			await draw(sample.eye)
			await draw(sample.eye)
			var rendered := root.get_texture().get_image()
			if rendered == null or rendered.get_width() != job.width or rendered.get_height() != job.height:
				fail("Unexpected native capture resolution")
				return
			var reference := Image.new()
			if reference.load(sample.reference_png) != OK:
				fail("Could not decode the browser reference PNG")
				return
			rgba(sample.native_rgba, rendered)
			rgba(sample.reference_rgba, reference)
			if rendered.save_png(sample.native_png) != OK:
				fail("Could not write the native screenshot")
				return
			var stats := capture_stats(viewport)
			stats["frame"] = sample.frame
			views.append(stats)
		info["views"] = views
	else:
		var gpu: Array[float] = []
		var cpu: Array[float] = []
		var intervals: Array[float] = []
		var previous := Time.get_ticks_usec()
		for i in job.positions.size():
			await draw(job.positions[i])
			var timestamp := Time.get_ticks_usec()
			if i >= job.warmup:
				gpu.append(RenderingServer.viewport_get_measured_render_time_gpu(viewport))
				cpu.append(RenderingServer.viewport_get_measured_render_time_cpu(viewport))
				intervals.append(float(timestamp - previous) / 1000.0)
			previous = timestamp
		info["gpu_ms"] = gpu
		info["render_cpu_ms"] = cpu
		info["draw_interval_ms"] = intervals

	file_json(job.result, info)
	quit()
