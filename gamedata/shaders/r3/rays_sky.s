function normal(shader, t_base, t_second, t_detail)
	shader:begin("stub_screen_space", "rays_sky")
		:fog(false)
		:zb(false, false)
		:blend(false, blend.one, blend.zero)
		:dx10cullmode(1)
		:dx10stencil(false, cmp_func.always, 255, 255,
			stencil_op.keep, stencil_op.keep, stencil_op.keep)
		:color_write_enable(false, false, false, true)
	shader:dx10texture("s_rays_surface", "$user$rays_surface")
	shader:dx10texture("s_rays_kept", "$user$rays_kept")
	shader:dx10texture("s_rays_light", "$user$rays_light")
end
