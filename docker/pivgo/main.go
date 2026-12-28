// The piv-go checks of the battery. Prints `ok`, `FAIL`, `no` or `CHANGED` per check, as battery.sh does, against the reader named by the argument.
// The card holds public test values only.
package main

import (
	"bytes"
	"crypto"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/x509"
	"crypto/x509/pkix"
	"errors"
	"fmt"
	"math/big"
	"os"
	"time"

	"github.com/go-piv/piv-go/v2/piv"
)

func check(name string, f func() error) {
	if err := f(); err != nil {
		fmt.Printf("FAIL %s\n       | %v\n", name, err)
		return
	}
	fmt.Printf("ok   %s\n", name)
}

// Something piv-go is known not to get from this card.
func limit(name string, f func() error) {
	if err := f(); err != nil {
		fmt.Printf("no   %s\n", name)
		return
	}
	fmt.Printf("CHANGED %s: a known limit now works; update ROADMAP.md\n", name)
}

// The PIN rule of the slot, SP 800-73-5 Part 1 Table 5. The card refuses a policy it would not enforce.
func policy(slot piv.Slot) piv.PINPolicy {
	switch slot {
	case piv.SlotSignature:
		return piv.PINPolicyAlways
	case piv.SlotCardAuthentication:
		return piv.PINPolicyNever
	}
	return piv.PINPolicyOnce
}

func generate(yk *piv.YubiKey, slot piv.Slot, alg piv.Algorithm) (crypto.PublicKey, error) {
	return yk.GenerateKey(piv.DefaultManagementKey, slot, piv.Key{
		Algorithm: alg, PINPolicy: policy(slot), TouchPolicy: piv.TouchPolicyNever,
	})
}

func private(yk *piv.YubiKey, slot piv.Slot, public crypto.PublicKey) (crypto.PrivateKey, error) {
	return yk.PrivateKey(slot, public, piv.KeyAuth{PIN: piv.DefaultPIN, PINPolicy: policy(slot)})
}

func signAndVerify(yk *piv.YubiKey, slot piv.Slot, public crypto.PublicKey) error {
	if public == nil {
		return errors.New("no key was generated")
	}
	key, err := private(yk, slot, public)
	if err != nil {
		return err
	}
	signer, ok := key.(crypto.Signer)
	if !ok {
		return fmt.Errorf("%T does not sign", key)
	}
	digest := sha256.Sum256([]byte("fakecard client battery"))
	signature, err := signer.Sign(rand.Reader, digest[:], crypto.SHA256)
	if err != nil {
		return err
	}
	switch p := public.(type) {
	case *ecdsa.PublicKey:
		if !ecdsa.VerifyASN1(p, digest[:], signature) {
			return errors.New("the signature does not verify")
		}
		return nil
	case *rsa.PublicKey:
		return rsa.VerifyPKCS1v15(p, crypto.SHA256, digest[:], signature)
	}
	return fmt.Errorf("unexpected public key %T", public)
}

func main() {
	var yk *piv.YubiKey
	check("piv-go opens the card", func() (err error) {
		yk, err = piv.Open(os.Args[1])
		return err
	})
	if yk == nil {
		return
	}
	defer yk.Close()

	check("reads the version", func() error {
		v := yk.Version()
		if v.Major == 0 {
			return errors.New("version 0")
		}
		return nil
	})
	limit("reads the serial number", func() error {
		_, err := yk.Serial()
		return err
	})
	check("reads the PIN retries", func() error {
		n, err := yk.Retries()
		if err == nil && n != 3 {
			return fmt.Errorf("%d retries, not 3", n)
		}
		return err
	})

	keys := map[string]crypto.PublicKey{}
	for _, g := range []struct {
		name string
		slot piv.Slot
		alg  piv.Algorithm
	}{
		{"P-256 in 9A", piv.SlotAuthentication, piv.AlgorithmEC256},
		{"P-384 in 9C", piv.SlotSignature, piv.AlgorithmEC384},
		{"RSA 2048 in 9E", piv.SlotCardAuthentication, piv.AlgorithmRSA2048},
		{"P-256 in 9D", piv.SlotKeyManagement, piv.AlgorithmEC256},
	} {
		check("generates "+g.name, func() error {
			public, err := generate(yk, g.slot, g.alg)
			if err == nil {
				keys[g.name] = public
			}
			return err
		})
	}

	check("signs with P-256 9A", func() error { return signAndVerify(yk, piv.SlotAuthentication, keys["P-256 in 9A"]) })
	check("signs with P-384 9C", func() error { return signAndVerify(yk, piv.SlotSignature, keys["P-384 in 9C"]) })
	check("signs with RSA 9E", func() error { return signAndVerify(yk, piv.SlotCardAuthentication, keys["RSA 2048 in 9E"]) })

	check("agrees a key with ECDH 9D", func() error {
		public, ok := keys["P-256 in 9D"].(*ecdsa.PublicKey)
		if !ok {
			return errors.New("no key was generated")
		}
		key, err := private(yk, piv.SlotKeyManagement, public)
		if err != nil {
			return err
		}
		card, ok := key.(*piv.ECDSAPrivateKey)
		if !ok {
			return fmt.Errorf("unexpected private key %T", key)
		}
		peer, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
		if err != nil {
			return err
		}
		got, err := card.SharedKey(&peer.PublicKey)
		if err != nil {
			return err
		}
		mine, err := peer.ECDH()
		if err != nil {
			return err
		}
		theirs, err := public.ECDH()
		if err != nil {
			return err
		}
		want, err := mine.ECDH(theirs)
		if err == nil && !bytes.Equal(got, want) {
			return errors.New("the shared secrets differ")
		}
		return err
	})

	check("stores and reads back a certificate", func() error {
		public, ok := keys["P-256 in 9A"].(*ecdsa.PublicKey)
		if !ok {
			return errors.New("no key was generated")
		}
		ca, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
		if err != nil {
			return err
		}
		template := &x509.Certificate{
			SerialNumber: big.NewInt(1),
			Subject:      pkix.Name{CommonName: "fakecard piv-go"},
			NotBefore:    time.Now().Add(-time.Hour),
			NotAfter:     time.Now().Add(time.Hour),
		}
		der, err := x509.CreateCertificate(rand.Reader, template, template, public, ca)
		if err != nil {
			return err
		}
		cert, err := x509.ParseCertificate(der)
		if err != nil {
			return err
		}
		if err := yk.SetCertificate(piv.DefaultManagementKey, piv.SlotAuthentication, cert); err != nil {
			return err
		}
		back, err := yk.Certificate(piv.SlotAuthentication)
		if err == nil && !bytes.Equal(back.Raw, der) {
			return errors.New("a different certificate came back")
		}
		return err
	})

	check("changes the PIN", func() error { return yk.SetPIN(piv.DefaultPIN, "654321") })
	check("changes the PUK", func() error { return yk.SetPUK(piv.DefaultPUK, "87654321") })
	check("unblocks with the PUK", func() error { return yk.Unblock("87654321", piv.DefaultPIN) })
	limit("changes the management key", func() error {
		return yk.SetManagementKey(piv.DefaultManagementKey, piv.DefaultManagementKey)
	})
}
