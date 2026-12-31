function normal(shader, t_base, t_second, t_detail)
	shader:begin("stub_screen_space", "rays_seen")
		:fog(false)
		:zb(false, false)
		:blend(true, blend.one, blend.invsrcalpha)
		:dx10cullmode(1)
		:dx10stencil(false, cmp_func.always, 255, 255,
			stencil_op.keep, stencil_op.keep, stencil_op.keep)
		:color_write_enable(true, true, true, false)
	shader:dx10texture("s_rays_seen", "$user$rays_seen")
end
