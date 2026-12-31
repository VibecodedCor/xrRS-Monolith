function normal(shader, t_base, t_second, t_detail)
	-- Only where hands and what they hold are: these are drawn into the nearest part of the depth.
	shader:begin("stub_screen_space", "rays_hands")
		:fog(false)
		:zb(true, false)
		:dx10zfunc(cmp_func.greater)
		:blend(false, blend.one, blend.zero)
		:dx10cullmode(1)
		:dx10stencil(false, cmp_func.always, 255, 255,
			stencil_op.keep, stencil_op.keep, stencil_op.keep)
		:color_write_enable(true, true, true, true)
	shader:dx10texture("s_rays_position", "$user$position")
end
