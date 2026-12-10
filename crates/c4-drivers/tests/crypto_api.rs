use c4_drivers::{DriverPackage, DriverRuntime, PackageLimits, RuntimeConfig};

fn execute(source: &str, max_bytes: usize) {
    let source = source.replace("]]>", "]]]]><![CDATA[>");
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{source}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    DriverRuntime::new(
        &package,
        RuntimeConfig {
            max_effect_bytes: max_bytes,
            ..RuntimeConfig::default()
        },
    )
    .unwrap();
}

#[test]
fn digest_table_and_exact_binary_hash_vectors() {
    execute(
        r#"
        local ds=C4:GetSupportedDigests()
        assert(ds.MD5.Size==16 and ds.SHA1.Size==20 and ds.SHA224.Size==28)
        assert(ds.SHA256.Size==32 and ds.SHA384.Size==48 and ds.SHA512.Size==64)
        local count=0;for name in pairs(ds) do count=count+1 end; assert(count==6)
        ds.SHA256.Size=1;assert(C4:GetSupportedDigests().SHA256.Size==32)
        local hash,err=C4:Hash('SHA256','abc',{return_encoding='HEX'})
        assert(hash=='ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad' and err==nil)
        assert(select('#',C4:Hash('SHA256','abc'))==1)
        assert(C4:Hash('SHA256','abc')==C4:Decode(hash,'HEX'))
        assert(C4:Hash('SHA256','AAH/AA==',{data_encoding='BASE64',return_encoding='HEX'})=='7d5c5de84c8ff4027cfb003aed237d4b27d0fe6edfb7e83e3e4bda87c5eec7d9')
        assert(C4:Hash('SHA256','',{return_encoding='HEX'})=='e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855')
        assert(C4:Hash('md5','616263',{data_encoding='HEX',return_encoding='BASE64'})=='kAFQmDzST7DWlj99KOF/cg==')
    "#,
        1 << 20,
    );
}

#[test]
fn hmac_order_and_encoding_match_rfc4231() {
    execute(
        r#"
        local out,err=C4:HMAC('SHA256',string.rep('0b',20),'Hi There',{key_encoding='HEX',return_encoding='HEX'})
        assert(out=='b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7' and err==nil)
        assert(C4:HMAC('SHA256','SmVmZQ==','7768617420646f2079612077616e7420666f72206e6f7468696e673f',
            {key_encoding='BASE64',data_encoding='HEX',return_encoding='HEX'})=='5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843')
    "#,
        1 << 20,
    );
}

#[test]
fn pbkdf2_binary_and_multiblock_vectors_match_independent_hashlib() {
    execute(
        r#"
        assert(C4:PBKDF2('SHA1','password','salt',1,20,{return_encoding='HEX'})=='0c60c80f961f0e71f3a9b524af6012062fe037a6')
        assert(C4:PBKDF2('SHA1','password','73616c74',2,20,{salt_encoding='HEX',return_encoding='HEX'})=='ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957')
        assert(C4:PBKDF2('SHA256','pass'..string.char(0)..'word','c2EAbHQ=',9,40,
            {salt_encoding='BASE64',return_encoding='HEX'})=='6e567b59190f862d5f934dec0fda30104f2a86d86330621159f6b41675a84a2196648c87db183062')
    "#,
        1 << 20,
    );
}

#[test]
fn documented_cipher_padding_nist_vectors_and_binary_roundtrips() {
    execute(
        r#"
        local ciphers=C4:GetSupportedCiphers()
        assert(ciphers['AES-256-CBC'].KeyLength==32 and ciphers['AES-256-CBC'].IVLength==16 and ciphers['AES-256-CBC'].BlockSize==16)
        local key='2b7e151628aed2a6abf7158809cf4f3c'
        local iv='000102030405060708090a0b0c0d0e0f'
        local data='6bc1bee22e409f96e93d7e117393172a'
        local opts={key_encoding='HEX',iv_encoding='HEX',data_encoding='HEX',return_encoding='HEX',padding=false}
        local encrypted,err=C4:Encrypt('AES-128-CBC',key,iv,data,opts)
        assert(encrypted=='7649abac8119b246cee98e9b12e9197d' and err==nil)
        assert(C4:Decrypt('AES-128-CBC',key,iv,encrypted,opts)==data)
        assert(C4:Encrypt('AES-128-CTR',key,'f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff',data,opts)=='874d6191b620e3261bef6864990db6ce')
        for name in pairs(ciphers) do
            for _,value in ipairs({'',string.char(0,128,255),'longer data '..string.rep('z',35)}) do
                local encrypted,err=C4:Encrypt(name,'key',nil,value,{return_encoding='BASE64'})
                assert(encrypted and err==nil)
                local decrypted,err=C4:Decrypt(name,'key','',encrypted,{data_encoding='BASE64'})
                assert(decrypted==value and err==nil)
            end
        end
        local short=C4:Encrypt('AES-256-CBC','key','iv','message')
        assert(short==C4:Encrypt('AES-256-CBC','key'..string.rep(string.char(0),29),'iv'..string.rep(string.char(0),14),'message'))
    "#,
        1 << 20,
    );
}

#[test]
fn errors_are_nil_message_pairs_and_do_not_include_private_inputs() {
    execute(
        r#"
        local secret='private key text'
        local function bad(fn)
            local values={fn()};assert(values[1]==nil and type(values[2])=='string' and #values[2]>0)
            assert(not string.find(values[2],secret,1,true));assert(select('#',fn())==2)
        end
        bad(function()return C4:Hash('UNKNOWN',secret) end)
        bad(function()return C4:Hash('SHA256',42) end)
        bad(function()return C4:Hash('SHA256',secret,{return_encoding='BAD'}) end)
        bad(function()return C4:Hash('SHA256','0',{data_encoding='HEX'}) end)
        bad(function()return C4:Hash('SHA256','@@',{data_encoding='BASE64'}) end)
        bad(function()return C4:Hash('SHA256',secret,{unknown='value'}) end)
        bad(function()return C4:Hash('SHA256',secret,{return_encoding=false}) end)
        bad(function()return C4:Hash('SHA256',secret,'options') end)
        bad(function()return C4:HMAC('SHA256','','data') end)
        bad(function()return C4:PBKDF2('SHA256',secret,'salt',0,32) end)
        bad(function()return C4:PBKDF2('SHA256',secret,'salt',1.5,32) end)
        bad(function()return C4:PBKDF2('SHA256',secret,'salt',1,0) end)
        bad(function()return C4:PBKDF2('SHA256',secret,'salt',1000001,32) end)
        bad(function()return C4:PBKDF2('SHA256',secret,'salt',600000,64) end)
        bad(function()return C4:Encrypt('UNKNOWN',secret,nil,'data') end)
        bad(function()return C4:Encrypt('AES-128-CBC',string.rep('k',17),nil,'data') end)
        bad(function()return C4:Encrypt('AES-128-CBC','key',string.rep('i',17),'data') end)
        bad(function()return C4:Encrypt('AES-128-CBC','key',nil,'short',{padding=false}) end)
        bad(function()return C4:Decrypt('AES-128-CBC','key',nil,'short') end)
        bad(function()return C4:Encrypt('AES-128-CBC','key',nil,'data',{padding='true'}) end)
        bad(function()return C4:Encrypt('AES-128-CBC','key',nil,'data',{iv_encoding='invalid'}) end)
        bad(function()return C4.Hash('SHA256','data') end)
    "#,
        1 << 20,
    );
}

#[test]
fn byte_limits_cover_input_decoding_output_expansion_and_cipher_padding() {
    execute(
        r#"
        assert(C4:Hash('SHA256',string.rep('x',65))==nil)
        assert(C4:Hash('SHA512','x',{return_encoding='HEX'})==nil)
        assert(C4:HMAC('SHA256',string.rep('k',40),string.rep('v',40))==nil)
        assert(C4:PBKDF2('SHA256','password','salt',1,65)==nil)
        assert(C4:Encrypt('AES-128-CBC','',nil,string.rep('d',64))==nil)
        assert(C4:Encrypt('AES-128-CBC','k',nil,string.rep('d',40),{return_encoding='HEX'})==nil)
        assert(C4:Hash('SHA256','x',{return_encoding='HEX'}))
    "#,
        64,
    );
}
