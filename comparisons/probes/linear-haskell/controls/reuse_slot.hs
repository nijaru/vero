{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE DataKinds #-}

module Main where

import GHC.Exts (Multiplicity(..))

data Msg = Msg { kind %'Many :: Int, value %'Many :: Int }
data Slot = Slot { unSlot %'Many :: Msg }

-- A linear input may be used once. Copying it from a list binding must reject.
duplicateFromList :: [Slot] %1 -> (Slot, Slot)
duplicateFromList (slot : _) = (slot, slot)

main :: IO ()
main = print 0
