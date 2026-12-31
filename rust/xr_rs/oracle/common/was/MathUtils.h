// Test-rig copy: what src/xrPhysics/MathUtils.h had for throws and ladders until Rust took over all that asked for it.
#pragma once
IC float to_mag_and_dir(const Fvector& in_v, Fvector& out_v)
{
	float mag = in_v.magnitude();
	if (!fis_zero(mag))
		out_v.mul(in_v, 1.f / mag);
	else
		out_v.set(0.f, 0.f, 0.f);
	return mag;
}

IC float to_mag_and_dir(Fvector& in_out_v)
{
	return to_mag_and_dir(in_out_v, in_out_v);
}

IC void prg_pos_on_axis(const Fvector& in_ax_p, const Fvector& in_ax_d, Fvector& in_out_pos)
{
	in_out_pos.sub(in_ax_p);
	float ax_mag = in_ax_d.magnitude();
	float prg = in_out_pos.dotproduct(in_ax_d) / ax_mag;
	in_out_pos.set(in_ax_d);
	in_out_pos.mul(prg / ax_mag);
	in_out_pos.add(in_ax_p);
}

IC void TransferenceToThrowVel(Fvector& in_transference_out_vel, float time, float gravity_accel)
{
	in_transference_out_vel.mul(1.f / time);
	in_transference_out_vel.y += time * gravity_accel / 2.f;
}

IC float ThrowMinVelTime(const Fvector& transference, float gravity_accel)
{
	return _sqrt(2.f * transference.magnitude() / gravity_accel);
}

//returns num result, tgA result tangents of throw angle 
IC u8 TransferenceAndThrowVelToTgA(const Fvector& transference, float throw_vel, float gravity_accel, Fvector2& tgA,
                                   float& s)
{
	float sqx = transference.x * transference.x + transference.z * transference.z;
	float sqv = throw_vel * throw_vel;
	float sqD4 = 1.f - gravity_accel / (sqv * sqv) * (2.f * transference.y * sqv + gravity_accel * sqx);
	if (sqD4 < 0.f) return 0;
	s = _sqrt(sqx);
	float mlt = sqv / (gravity_accel * s);
	if (sqD4 == 0.f)
	{
		tgA.x = tgA.y = mlt;
		return 1;
	}
	float D4 = _sqrt(sqD4);
	tgA.x = mlt * (1.f - D4);
	tgA.y = mlt * (1.f + D4);
	return 2;
}

IC u8 TransferenceAndThrowVelToTgA(const Fvector& transference, float throw_vel, float gravity_accel, Fvector2& tgA)
{
	float s;
	return TransferenceAndThrowVelToTgA(transference, throw_vel, gravity_accel, tgA, s);
}
