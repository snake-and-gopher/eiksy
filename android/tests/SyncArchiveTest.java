package com.snakeandgopher.eiksy.preview;

public class SyncArchiveTest {
    public static void main(String[] args) throws Exception {
        String pass = "test sync 🔑 2027";
        String rust = "EIKSY1.HIzdR9ZPhe3E1RHQNc8TJyQ/WHaWg66fpKyaOOjRAH2Ai4m26kHvO+8HhN/2Zj+r0eElM8HvAK0=";
        assert SyncArchive.crypt(pass, rust, false).equals("Москва");
        String java = SyncArchive.crypt(pass, "Москва", true);
        assert SyncArchive.crypt(pass, java, false).equals("Москва");
        try {
            SyncArchive.crypt(pass, rust.replace("HIzd","IIzd"), false);
            throw new AssertionError("Accepted damaged archive");
        } catch (Exception expected) {}
        System.out.println(java);
    }
}
