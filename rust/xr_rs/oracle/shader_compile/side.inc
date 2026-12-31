struct CRender
{
	enum { MSAA_ATEST_NONE, MSAA_ATEST_DX10_0_ATOC, MSAA_ATEST_DX10_1_NATIVE, MSAA_ATEST_DX10_1_ATOC };
	decltype(now.o)& o = now.o;
	std::vector<D3D_SHADER_MACRO> m_ShaderOptions;
	FS_FileSet m_file_set;
	const char* getShaderPath() { return "r3\\"; }
	HRESULT shader_compile(LPCSTR name, DWORD const* pSrcData, UINT SrcDataLen, LPCSTR pFunctionName, LPCSTR pTarget, DWORD Flags, void*& result);
} RImplementation;
static CRender* Render = &RImplementation;
static HWStub HW;
static EngineStub Engine;
